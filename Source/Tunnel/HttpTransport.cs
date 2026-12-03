using System.Collections.Concurrent;
using System.Net;
using System.Net.Http.Json;
using System.Net.Sockets;
using System.Net.WebSockets;
using System.Security.Cryptography;
using System.Text;
using System.Threading.Channels;
using Microsoft.AspNetCore.Builder;
using Microsoft.AspNetCore.Hosting;
using Microsoft.AspNetCore.Http;
using Microsoft.Extensions.Logging;

static class HttpTransport {
 sealed class Session(TcpClient client) : IDisposable {
  public readonly string Id=Guid.NewGuid().ToString("N");
  public readonly TcpClient Client=client;
  public readonly Channel<byte[]> Out=Channel.CreateBounded<byte[]>(64);
  public readonly CancellationTokenSource Stop=new();
  public readonly SemaphoreSlim Gate=new(1,1);
  public DateTime Last=DateTime.UtcNow;
  public long Up,Down;
  public bool Closed;
  // 0: unclaimed, 1: HTTP polling, 2: binary stream.
  public int Transport;
  public int PendingUpgrade;
  public void Dispose(){Stop.Cancel();Client.Dispose();Out.Writer.TryComplete();}
 }
 public record Work(string? Id,bool Stream=false);
 public record Request(byte[] Data,bool Eof);
 public record Response(byte[] Data,bool Eof);
 static async Task Collect(Stream stream,ChannelWriter<byte[]> writer,CancellationToken ct){
  try{while(true){var data=new byte[16384];var n=await stream.ReadAsync(data,ct);if(n==0)break;await writer.WriteAsync(data[..n],ct);}}
  catch(Exception e)when(e is IOException or OperationCanceledException or ObjectDisposedException){if(!ct.IsCancellationRequested)Console.WriteLine("Local TCP read: "+e.Message);}
  finally{writer.TryComplete();}
 }
 const int MaxBatchBytes=131072;
 static byte[] Drain(ChannelReader<byte[]> reader){
  // Each channel has one consumer. Keep the next complete chunk queued if
  // adding it would exceed the HTTP payload limit; never consume then discard.
  using var m=new MemoryStream();
  while(reader.TryPeek(out var next) && m.Length+next.Length<=MaxBatchBytes){
   if(!reader.TryRead(out var data))break;
   m.Write(data);
  }
  return m.ToArray();
 }
 static async Task PauseForData(ChannelReader<byte[]> reader,int ms,CancellationToken ct){
  using var timeout=CancellationTokenSource.CreateLinkedTokenSource(ct);timeout.CancelAfter(ms);
  try{await reader.WaitToReadAsync(timeout.Token);}catch(OperationCanceledException)when(!ct.IsCancellationRequested){}
 }
 public static async Task Run(Config cfg){
  Console.WriteLine("Diagnostics v8; binary WebSocket streaming with v7 HTTP polling compatibility");
  Console.WriteLine("HTTP traffic and shared key are NOT encrypted. Existing VNC authentication is unchanged.");
  if(cfg.Role=="A")await RunA(cfg);else await RunB(cfg);
 }
 static async Task RunA(Config cfg){
  var sessions=new ConcurrentDictionary<string,Session>();var waiting=Channel.CreateBounded<string>(16);
  var builder=WebApplication.CreateSlimBuilder();builder.Logging.ClearProviders();
  builder.WebHost.UseKestrel(options=>{options.Listen(IPAddress.Any,cfg.TunnelPort);options.Limits.MaxRequestBodySize=524288;});
  var app=builder.Build();
  app.UseWebSockets(new WebSocketOptions { KeepAliveInterval = TimeSpan.FromSeconds(10), KeepAliveTimeout = TimeSpan.FromSeconds(15) });
  app.Use(async(ctx,next)=>{
   var got=Encoding.UTF8.GetBytes(ctx.Request.Headers["X-Tunnel-Key"].ToString());var expected=Encoding.UTF8.GetBytes(cfg.Token);
   if(!CryptographicOperations.FixedTimeEquals(got,expected)){ctx.Response.StatusCode=403;return;}
   ctx.Response.Headers.CacheControl="no-store";await next(ctx);
  });
  app.MapPost("/v7/work",async(HttpContext ctx)=>{
   using var timeout=CancellationTokenSource.CreateLinkedTokenSource(ctx.RequestAborted);timeout.CancelAfter(TimeSpan.FromSeconds(10));
   try{while(true){var id=await waiting.Reader.ReadAsync(timeout.Token);if(sessions.ContainsKey(id)){Console.WriteLine("HTTP assigned session "+id[..8]);return Results.Json(new Work(id,cfg.EnableStreaming));}}}
   catch(OperationCanceledException){return Results.Json(new Work(null));}
  });
  app.MapPost("/v7/session/{id}",async(string id,Request request,HttpContext ctx)=>{
   if(!sessions.TryGetValue(id,out var session))return Results.NotFound();
   if(!await session.Gate.WaitAsync(0,ctx.RequestAborted))return Results.Conflict();
   try{
    if(request.Data.Length>MaxBatchBytes){Console.WriteLine($"HTTP rejected payload: {request.Data.Length} bytes; limit {MaxBatchBytes}");return Results.BadRequest(new{error="payload_too_large",bytes=request.Data.Length,limit=MaxBatchBytes});}
    var transport=Interlocked.CompareExchange(ref session.Transport,1,0);
    if(transport==2)return Results.Conflict();
    if(transport==0)_=Collect(session.Client.GetStream(),session.Out.Writer,session.Stop.Token);
    session.Last=DateTime.UtcNow;
    if(request.Data.Length>0){await session.Client.GetStream().WriteAsync(request.Data,ctx.RequestAborted).AsTask().WaitAsync(TimeSpan.FromSeconds(10));session.Down+=request.Data.Length;}
    await PauseForData(session.Out.Reader,150,ctx.RequestAborted);var data=Drain(session.Out.Reader);session.Up+=data.Length;
    var eof=request.Eof || session.Out.Reader.Completion.IsCompleted;
    if(request.Data.Length>0 || data.Length>0)Console.WriteLine($"HTTP {id[..8]}: Viewer->B={session.Up}; B->Viewer={session.Down} bytes");
    if(eof){session.Closed=true;sessions.TryRemove(id,out _);session.Dispose();Console.WriteLine("HTTP session ended "+id[..8]);}
    return Results.Json(new Response(data,eof));
   }catch(Exception e)when(e is IOException or OperationCanceledException or TimeoutException or ObjectDisposedException){
    Console.WriteLine("HTTP session "+id[..8]+": "+e.Message);sessions.TryRemove(id,out _);session.Dispose();return Results.StatusCode(410);
   }finally{session.Gate.Release();}
  });
  app.MapGet("/v8/session/{id}/stream", async (string id,HttpContext ctx) =>
  {
   if(!cfg.EnableStreaming || !sessions.TryGetValue(id,out var session)) { ctx.Response.StatusCode=404; return; }
   if(!ctx.WebSockets.IsWebSocketRequest) { ctx.Response.StatusCode=400; return; }
   if(Volatile.Read(ref session.Transport)!=0 || Interlocked.Exchange(ref session.PendingUpgrade,1)!=0)
   { ctx.Response.StatusCode=409; return; }
   bool claimed=false;
   try
   {
    using var socket=await ctx.WebSockets.AcceptWebSocketAsync();
    using var stop=CancellationTokenSource.CreateLinkedTokenSource(ctx.RequestAborted,session.Stop.Token);
    if(!await StreamingTransport.WaitForBegin(socket,stop.Token))return;
    claimed=Interlocked.CompareExchange(ref session.Transport,2,0)==0;
    if(!claimed)return;
    Console.WriteLine("WebSocket forwarding session "+id[..8]);
    await StreamingTransport.Relay(socket,session.Client.GetStream(),stop.Token);
   }
   catch(Exception error) when(error is IOException or OperationCanceledException or WebSocketException or ObjectDisposedException)
   { if(claimed)Console.WriteLine("WebSocket session "+id[..8]+" ended: "+error.GetType().Name); }
   finally
   {
    Volatile.Write(ref session.PendingUpgrade,0);
    if(claimed && sessions.TryRemove(id,out var closed))closed.Dispose();
   }
  });
  app.MapPost("/v7/session/{id}/close",(string id)=>{if(sessions.TryRemove(id,out var session)){session.Dispose();Console.WriteLine("B closed session "+id[..8]);}return Results.Ok();});
  var local=new TcpListener(IPAddress.Parse(cfg.ViewerListenAddress),cfg.LocalPort);local.Start();await app.StartAsync();
  Console.WriteLine($"A ready: B uses http://A:{cfg.TunnelPort}; Viewer/Proxy listening on {cfg.ViewerListenAddress}:{cfg.LocalPort}");
  _=Task.Run(async()=>{while(true){await Task.Delay(5000);foreach(var pair in sessions){if(Volatile.Read(ref pair.Value.Transport)!=2 && DateTime.UtcNow-pair.Value.Last>TimeSpan.FromSeconds(45) && sessions.TryRemove(pair.Key,out var expired)){expired.Dispose();Console.WriteLine("HTTP expired session "+pair.Key[..8]);}}}});
  try{while(true){var tcp=await local.AcceptTcpClientAsync();tcp.NoDelay=true;var session=new Session(tcp);if(sessions.Count>=16){session.Dispose();continue;}sessions[session.Id]=session;
   if(!waiting.Writer.TryWrite(session.Id)){sessions.TryRemove(session.Id,out _);session.Dispose();continue;}
   Console.WriteLine("Viewer accepted "+session.Id[..8]);
  }}finally{local.Stop();foreach(var s in sessions.Values)s.Dispose();await app.DisposeAsync();}
 }
 static async Task RunB(Config cfg){
  using var handler=new SocketsHttpHandler{UseProxy=false,AllowAutoRedirect=false,MaxConnectionsPerServer=Math.Max(12,cfg.TunnelWorkers+4),ConnectTimeout=TimeSpan.FromSeconds(10)};
  using var streamingClient=new HttpMessageInvoker(handler,disposeHandler:false);
  using var http=new HttpClient(handler){BaseAddress=new Uri($"http://{cfg.AHost}:{cfg.TunnelPort}"),Timeout=TimeSpan.FromSeconds(25),DefaultRequestVersion=HttpVersion.Version11,DefaultVersionPolicy=HttpVersionPolicy.RequestVersionExact};
  http.DefaultRequestHeaders.Add("X-Tunnel-Key",cfg.Token);
  Console.WriteLine($"B -> {http.BaseAddress}; forwarding to {cfg.CHost}:{cfg.CPort}; {cfg.TunnelWorkers} HTTP workers");
  async Task Worker(){while(true){string? id=null;bool streamStarted=false;try{
   using var workResponse=await http.PostAsync("/v7/work",new StringContent(""));workResponse.EnsureSuccessStatusCode();var work=await workResponse.Content.ReadFromJsonAsync<Work>();id=work?.Id;if(id==null)continue;
   using var tcp=new TcpClient{NoDelay=true};await tcp.ConnectAsync(cfg.CHost,cfg.CPort).WaitAsync(TimeSpan.FromSeconds(8));
   if(cfg.EnableStreaming && work!.Stream)
   {
    using var socket=await StreamingTransport.Connect(http.BaseAddress!,id,cfg.Token,streamingClient);
    if(socket!=null)
    {
     using var beginTimeout=new CancellationTokenSource(TimeSpan.FromSeconds(5));
     await StreamingTransport.Begin(socket,beginTimeout.Token);
     streamStarted=true;
     Console.WriteLine("WebSocket forwarding session "+id[..8]);
     await StreamingTransport.Relay(socket,tcp.GetStream(),CancellationToken.None);
     continue;
    }
    Console.WriteLine("WebSocket upgrade unavailable; using v7 HTTP polling for session "+id[..8]);
   }
   Console.WriteLine("HTTP forwarding session "+id[..8]);
   using var stop=new CancellationTokenSource();var queue=Channel.CreateBounded<byte[]>(64);var collect=Collect(tcp.GetStream(),queue.Writer,stop.Token);long sent=0,received=0;
   try{while(true){await PauseForData(queue.Reader,75,stop.Token);var data=Drain(queue.Reader);sent+=data.Length;var eof=queue.Reader.Completion.IsCompleted;
    using var response=await http.PostAsJsonAsync("/v7/session/"+id,new Request(data,eof));if(!response.IsSuccessStatusCode)throw new IOException($"HTTP {(int)response.StatusCode} {response.ReasonPhrase}: "+await response.Content.ReadAsStringAsync());var result=await response.Content.ReadFromJsonAsync<Response>() ?? throw new IOException("Invalid HTTP response");
    if(result.Data.Length>0){await tcp.GetStream().WriteAsync(result.Data).AsTask().WaitAsync(TimeSpan.FromSeconds(10));received+=result.Data.Length;}
    if(data.Length>0 || result.Data.Length>0)Console.WriteLine($"HTTP {id[..8]}: A->target={received}; target->A={sent} bytes");if(eof || result.Eof)break;
   }}finally{stop.Cancel();tcp.Dispose();await collect;}
  }catch(Exception e){Console.WriteLine("HTTP retry: "+e.Message);await Task.Delay(2000);}
   finally{if(id!=null && !streamStarted){try{using var close=await http.PostAsync("/v7/session/"+id+"/close",new StringContent(""));}catch{}}}
  }}
  await Task.WhenAll(Enumerable.Range(0,cfg.TunnelWorkers).Select(_=>Worker()));
 }
}
