using System.Net;
using System.Net.Sockets;
using System.Net.Security;
using System.Security.Cryptography;
using System.Security.Cryptography.X509Certificates;
using System.Text;
using System.Text.Json;
using System.Threading.Channels;

class Config {
 public int TunnelWorkers {get;set;}=16;
 public bool UseHttp {get;set;}=false;
 public bool EnableStreaming {get;set;}=true;
 public bool UseFraming {get;set;}=false;
 public bool UseTls {get;set;}=true;
 public string Role {get;set;}="A";
 public string AHost {get;set;}="127.0.0.1";
 public int TunnelPort {get;set;}=8080;
 public string ViewerListenAddress {get;set;}="127.0.0.1";
 public int LocalPort {get;set;}=15900;
 public string CHost {get;set;}="127.0.0.1";
 public int CPort {get;set;}=5900;
 public string Token {get;set;}="";
 public string CertificateSha256 {get;set;}="";
}
class Program {
 static Config cfg=new();
 static readonly Channel<Stream> pool=Channel.CreateBounded<Stream>(16);
 static async Task Main(string[] args) {
  try {
   if(args.Contains("--init")){ Init(); return; }
   cfg=JsonSerializer.Deserialize<Config>(File.ReadAllText(Path.Combine(AppContext.BaseDirectory,"config.json")))!;
   if(cfg.TunnelWorkers<1 || cfg.TunnelWorkers>16)throw new Exception("TunnelWorkers must be between 1 and 16; Gateway supports at most 16 simultaneous channels.");
   if(args.Contains("--probe")){using var c=new TcpClient(); await c.ConnectAsync("127.0.0.1",cfg.LocalPort).WaitAsync(TimeSpan.FromSeconds(10)); var b=new byte[12]; await c.GetStream().ReadExactlyAsync(b).AsTask().WaitAsync(TimeSpan.FromSeconds(15)); Console.WriteLine("VNC greeting: "+Encoding.ASCII.GetString(b)); if(!Encoding.ASCII.GetString(b).StartsWith("RFB ")) throw new Exception("Unexpected VNC greeting"); return;}
   if(cfg.UseHttp){await HttpTransport.Run(cfg);return;}
   if(cfg.Role=="A") await RunA(); else await RunB();
  } catch(Exception e){Console.Error.WriteLine(e.Message); Environment.ExitCode=1;}
 }
 static string Details(Exception e){var parts=new List<string>(); for(Exception? x=e;x!=null;x=x.InnerException)parts.Add(x.GetType().Name+": "+x.Message);return string.Join(" -> ",parts);}
 static bool VerifyCertificate(X509Certificate? cert){
  if(cert==null){Console.WriteLine("TLS: A supplied no certificate");return false;}
  var actual=Convert.ToHexString(SHA256.HashData(cert.GetRawCertData()));
  var match=actual.Equals(cfg.CertificateSha256,StringComparison.OrdinalIgnoreCase);
  Console.WriteLine("TLS certificate received. SHA256="+actual+"; match="+match);
  if(!match)Console.WriteLine("CERTIFICATE MISMATCH. Expected="+cfg.CertificateSha256+". Verify A/server.pfx and B/config.json came from the same deployment.");
  return match;
 }
 static void Init(){
  using var rsa=RSA.Create(3072); var req=new CertificateRequest("CN=PortableVncTunnel",rsa,HashAlgorithmName.SHA256,RSASignaturePadding.Pkcs1);
  using var cert=req.CreateSelfSigned(DateTimeOffset.UtcNow.AddDays(-1),DateTimeOffset.UtcNow.AddYears(5));
  File.WriteAllBytes("A/server.pfx",cert.Export(X509ContentType.Pfx));
  var token=Convert.ToHexString(RandomNumberGenerator.GetBytes(32)); var pin=cert.GetCertHashString(HashAlgorithmName.SHA256);
  foreach(var role in new[]{"A","B"}) File.WriteAllText(role+"/config.json",JsonSerializer.Serialize(new Config{Role=role,Token=token,CertificateSha256=pin},new JsonSerializerOptions{WriteIndented=true}));
 }
 static async Task<string> Line(Stream s){var bytes=new List<byte>(); var b=new byte[1]; while(bytes.Count<256){if(await s.ReadAsync(b)==0)throw new IOException("Connection closed"); if(b[0]==10)return Encoding.UTF8.GetString(bytes.ToArray()); bytes.Add(b[0]);}throw new IOException("Invalid handshake");}
 static Task Send(Stream s,string t)=>s.WriteAsync(Encoding.UTF8.GetBytes(t+"\n")).AsTask();
 static int sessionId;
 static async Task Bridge(Stream a,Stream b){
  var id=Interlocked.Increment(ref sessionId); using var stop=new CancellationTokenSource(); long ab=0,ba=0;
  async Task Pump(Stream from,Stream to,bool forward){var buf=new byte[16384]; while(true){var n=await from.ReadAsync(buf,stop.Token);if(n==0){Console.WriteLine($"Session {id}: {(forward ? "upstream" : "downstream")} EOF");return;}await to.WriteAsync(buf.AsMemory(0,n),stop.Token);if(forward)Interlocked.Add(ref ab,n);else Interlocked.Add(ref ba,n);}}
  var x=Pump(a,b,true);var y=Pump(b,a,false);
  var report=Task.Run(async()=>{try{while(true){await Task.Delay(10000,stop.Token);Console.WriteLine($"Session {id}: upstream={Interlocked.Read(ref ab)} bytes; downstream={Interlocked.Read(ref ba)} bytes");}}catch(OperationCanceledException){}});
  await Task.WhenAny(x,y);stop.Cancel();try{await Task.WhenAll(x,y);}catch(Exception e){if(e is not OperationCanceledException)Console.WriteLine($"Session {id}: "+Details(e));}await report;
  Console.WriteLine($"Session {id} ended: upstream={ab} bytes; downstream={ba} bytes");
 }
 static async Task RunA(){
  using var cert=cfg.UseTls ? X509CertificateLoader.LoadPkcs12FromFile(Path.Combine(AppContext.BaseDirectory,"server.pfx"),null) : null;
  Console.WriteLine(cfg.UseTls ? "A certificate SHA256="+cert!.GetCertHashString(HashAlgorithmName.SHA256) : "PLAIN TCP MODE: traffic and shared key are NOT encrypted");
  Console.WriteLine("Transport="+(cfg.UseFraming ? "F6 base64 records + SHA256 integrity checks (NOT encryption)" : "raw TCP"));
  Console.WriteLine("Runtime="+Environment.Version+"; OS="+System.Runtime.InteropServices.RuntimeInformation.OSDescription);
  var remote=new TcpListener(IPAddress.Any,cfg.TunnelPort); remote.Start();
  var local=new TcpListener(IPAddress.Parse(cfg.ViewerListenAddress),cfg.LocalPort); local.Start();
  Console.WriteLine($"A ready. B connects to TCP {cfg.TunnelPort}; VNC Viewer connects to 127.0.0.1::{cfg.LocalPort}");
  _=Task.Run(async()=>{while(true){var tcp=await remote.AcceptTcpClientAsync(); tcp.NoDelay=true; _=Task.Run(async()=>{Stream ssl=tcp.GetStream(); try{Console.WriteLine("Incoming B connection: "+tcp.Client.RemoteEndPoint); if(cfg.UseTls){var tls=new SslStream(ssl,false); ssl=tls; await tls.AuthenticateAsServerAsync(new SslServerAuthenticationOptions{ServerCertificate=cert}).WaitAsync(TimeSpan.FromSeconds(15));} var token=await Line(ssl).WaitAsync(TimeSpan.FromSeconds(10)); if(!CryptographicOperations.FixedTimeEquals(Encoding.UTF8.GetBytes(token),Encoding.UTF8.GetBytes((cfg.UseFraming ? "F6:" : "")+cfg.Token)))throw new IOException("Shared key or UseFraming mode mismatch; update BOTH ends"); await Send(ssl,cfg.UseFraming ? "READY-F6" : "READY"); if(!pool.Writer.TryWrite(ssl))throw new IOException("Pool full"); Console.WriteLine("B authenticated; tunnel ready");}catch(Exception e){Console.WriteLine("B handshake rejected: "+Details(e));ssl.Dispose();tcp.Dispose();}});}});
  while(true){var client=await local.AcceptTcpClientAsync(); client.NoDelay=true; _=Task.Run(async()=>{using(client){Stream? tunnel=null; try{using var timeout=new CancellationTokenSource(TimeSpan.FromSeconds(12)); while(true){tunnel=await pool.Reader.ReadAsync(timeout.Token); try{await Send(tunnel,"GO").WaitAsync(timeout.Token); var answer=await Line(tunnel).WaitAsync(timeout.Token); if(answer!="OK")throw new IOException(answer); break;}catch{tunnel.Dispose();tunnel=null; if(timeout.IsCancellationRequested)throw;}} Console.WriteLine("VNC session connected"); await Bridge(client.GetStream(),cfg.UseFraming ? new FramedStream(tunnel) : tunnel);}catch(Exception e){Console.WriteLine("Session: "+e.Message);}finally{tunnel?.Dispose();}}});}
 }
 static async Task RunB(){Console.WriteLine("Diagnostics v6; Runtime="+Environment.Version+"; OS="+System.Runtime.InteropServices.RuntimeInformation.OSDescription); Console.WriteLine(cfg.UseTls ? "TLS MODE" : "PLAIN TCP MODE: traffic and shared key are NOT encrypted"); Console.WriteLine("Transport="+(cfg.UseFraming ? "F6 base64 records + SHA256 integrity checks (NOT encryption)" : "raw TCP")); Console.WriteLine($"B connecting to {cfg.AHost}:{cfg.TunnelPort}, forwarding to {cfg.CHost}:{cfg.CPort}; {cfg.TunnelWorkers} tunnel workers"); await Task.WhenAll(Enumerable.Range(0,cfg.TunnelWorkers).Select(_=>Worker()));}
 static async Task Worker(){while(true){var phase="TCP connection to A"; try{using var tcp=new TcpClient(); tcp.NoDelay=true; await tcp.ConnectAsync(cfg.AHost,cfg.TunnelPort).WaitAsync(TimeSpan.FromSeconds(10)); using Stream ssl=cfg.UseTls ? new SslStream(tcp.GetStream(),false,(_,cert,_,_)=>VerifyCertificate(cert)) : tcp.GetStream(); if(cfg.UseTls){phase="TLS handshake with A"; await ((SslStream)ssl).AuthenticateAsClientAsync(cfg.AHost).WaitAsync(TimeSpan.FromSeconds(15));} phase="Shared key authentication"; await Send(ssl,(cfg.UseFraming ? "F6:" : "")+cfg.Token); if(await Line(ssl).WaitAsync(TimeSpan.FromSeconds(10))!=(cfg.UseFraming ? "READY-F6" : "READY"))throw new IOException("A did not acknowledge authentication; update BOTH A and B executables"); Console.WriteLine("Tunnel authenticated; waiting for A VNC Viewer"); phase="Waiting for A VNC request (idle connection may have been closed)"; if(await Line(ssl)!="GO")throw new IOException("Invalid request"); phase="Connection to C VNC Server"; using var target=new TcpClient(); target.NoDelay=true; try{await target.ConnectAsync(cfg.CHost,cfg.CPort).WaitAsync(TimeSpan.FromSeconds(8));}catch{await Send(ssl,"C connection failed");throw;} await Send(ssl,"OK"); Console.WriteLine("Forwarding VNC session"); await Bridge(cfg.UseFraming ? new FramedStream(ssl) : ssl,target.GetStream());}catch(Exception e){Console.WriteLine("Retry ["+phase+"]: "+Details(e));}await Task.Delay(2000);}}
}

// Record transport only: base64 and checksums are not encryption or a MAC.
sealed class FramedStream(Stream inner):Stream {
 byte[] pending=[]; int offset; long sent,received; readonly byte[] readBuffer=new byte[32768];int readOffset,readCount;
 public override bool CanRead=>true;public override bool CanWrite=>true;public override bool CanSeek=>false;
 public override long Length=>throw new NotSupportedException();public override long Position{get=>throw new NotSupportedException();set=>throw new NotSupportedException();}
 public override void Flush(){} public override Task FlushAsync(CancellationToken ct)=>Task.CompletedTask;
 public override int Read(byte[] b,int o,int n)=>throw new NotSupportedException();
 public override void Write(byte[] b,int o,int n)=>throw new NotSupportedException();
 public override long Seek(long o,SeekOrigin s)=>throw new NotSupportedException();public override void SetLength(long n)=>throw new NotSupportedException();
 public override async ValueTask<int> ReadAsync(Memory<byte> dst,CancellationToken ct=default){
  if(dst.Length==0)return 0;
  if(offset==pending.Length){
   var line=new List<byte>();
   while(true){
    if(readOffset==readCount){readCount=await inner.ReadAsync(readBuffer,ct);readOffset=0;if(readCount==0){if(line.Count==0)return 0;throw new IOException("Incomplete F6 record");}}
    var end=Array.IndexOf(readBuffer,(byte)10,readOffset,readCount-readOffset);var count=(end<0 ? readCount : end)-readOffset;
    line.AddRange(readBuffer.AsSpan(readOffset,count).ToArray());readOffset+=count;if(line.Count>23000)throw new IOException("Oversize F6 record");if(end>=0){readOffset++;break;}
   }
   var parts=Encoding.ASCII.GetString(line.ToArray()).Split(' ');
   if(parts.Length!=4 || parts[0]!="F6" || !long.TryParse(parts[1],out var seq) || seq!=received+1)throw new IOException("Invalid F6 record sequence");
   pending=Convert.FromBase64String(parts[3]);offset=0;
   if(pending.Length==0 || pending.Length>16384 || !Convert.ToHexString(SHA256.HashData(pending)).Equals(parts[2],StringComparison.Ordinal))throw new IOException("F6 record checksum failed");
   received=seq; if(received<=8)Console.WriteLine($"F6 received record {received}, {pending.Length} bytes, checksum OK");
  }
  var size=Math.Min(dst.Length,pending.Length-offset);pending.AsMemory(offset,size).CopyTo(dst);offset+=size;return size;
 }
 public override Task<int> ReadAsync(byte[] b,int o,int n,CancellationToken ct)=>ReadAsync(b.AsMemory(o,n),ct).AsTask();
 public override async ValueTask WriteAsync(ReadOnlyMemory<byte> data,CancellationToken ct=default){
  while(data.Length>0){var n=Math.Min(data.Length,16384);var chunk=data.Slice(0,n).ToArray();var seq=++sent;var record=Encoding.ASCII.GetBytes($"F6 {seq} {Convert.ToHexString(SHA256.HashData(chunk))} {Convert.ToBase64String(chunk)}\n");await inner.WriteAsync(record,ct);if(seq<=8)Console.WriteLine($"F6 sent record {seq}, {n} bytes");data=data.Slice(n);}
 }
 public override Task WriteAsync(byte[] b,int o,int n,CancellationToken ct)=>WriteAsync(b.AsMemory(o,n),ct).AsTask();
}
