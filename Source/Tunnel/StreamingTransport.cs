using System.Net;
using System.Net.WebSockets;

static class StreamingTransport
{
    public static async Task<ClientWebSocket?> Connect(Uri origin, string id, string key,
        HttpMessageInvoker client)
    {
        var uri = new UriBuilder(origin) { Scheme = "ws", Path = $"/v8/session/{id}/stream" }.Uri;
        var socket = new ClientWebSocket();
        socket.Options.SetRequestHeader("X-Tunnel-Key", key);
        socket.Options.CollectHttpResponseDetails = true;
        socket.Options.KeepAliveInterval = TimeSpan.FromSeconds(10);
        socket.Options.KeepAliveTimeout = TimeSpan.FromSeconds(15);
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(5));
        try
        {
            await socket.ConnectAsync(uri, client, timeout.Token);
            return socket;
        }
        catch (Exception error) when (error is WebSocketException or HttpRequestException or OperationCanceledException)
        {
            var status = socket.HttpStatusCode;
            socket.Dispose();
            if (status is HttpStatusCode.Forbidden or HttpStatusCode.Unauthorized)
                throw;
            return null;
        }
    }

    public static Task Begin(WebSocket socket, CancellationToken cancellation) =>
        socket.SendAsync(ArraySegment<byte>.Empty, WebSocketMessageType.Binary, true, cancellation);

    public static async Task<bool> WaitForBegin(WebSocket socket, CancellationToken cancellation)
    {
        using var timeout = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
        timeout.CancelAfter(TimeSpan.FromSeconds(6));
        var marker = await socket.ReceiveAsync(new byte[1].AsMemory(), timeout.Token);
        return marker.MessageType == WebSocketMessageType.Binary && marker.EndOfMessage && marker.Count == 0;
    }

    public static async Task Relay(WebSocket socket, Stream tcp, CancellationToken cancellation)
    {
        using var stop = CancellationTokenSource.CreateLinkedTokenSource(cancellation);
        var fromTcp = TcpToSocket(socket, tcp, stop.Token);
        var toTcp = SocketToTcp(socket, tcp, stop.Token);
        var completed = await Task.WhenAny(fromTcp, toTcp);
        try { await completed; }
        finally
        {
            // Let a normal close go out before cancelling an in-flight receive.
            var other = completed == fromTcp ? toTcp : fromTcp;
            if ((completed == fromTcp || socket.State == WebSocketState.CloseReceived) && completed.IsCompletedSuccessfully)
            {
                if (completed == toTcp)
                {
                    stop.Cancel();
                    try { await other; }
                    catch (Exception error) when (error is IOException or WebSocketException or OperationCanceledException or ObjectDisposedException) { }
                }
                if (socket.State is WebSocketState.Open or WebSocketState.CloseReceived)
                {
                    using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(1));
                    try { await socket.CloseOutputAsync(WebSocketCloseStatus.NormalClosure, null, timeout.Token); }
                    catch (Exception error) when (error is WebSocketException or OperationCanceledException or ObjectDisposedException) { }
                }
            }
            stop.Cancel();
            try { await other; }
            catch (Exception error) when (error is IOException or WebSocketException or OperationCanceledException or ObjectDisposedException) { }
        }
    }

    static async Task TcpToSocket(WebSocket socket, Stream tcp, CancellationToken cancellation)
    {
        var buffer = new byte[65536];
        while (true)
        {
            int size = await tcp.ReadAsync(buffer.AsMemory(), cancellation);
            if (size == 0) return;
            await socket.SendAsync(buffer.AsMemory(0, size), WebSocketMessageType.Binary, true, cancellation);
        }
    }

    static async Task SocketToTcp(WebSocket socket, Stream tcp, CancellationToken cancellation)
    {
        var buffer = new byte[65536];
        while (true)
        {
            var message = await socket.ReceiveAsync(buffer.AsMemory(), cancellation);
            if (message.MessageType == WebSocketMessageType.Close) return;
            if (message.MessageType != WebSocketMessageType.Binary) throw new IOException("Expected binary tunnel data");
            if (message.Count > 0) await tcp.WriteAsync(buffer.AsMemory(0, message.Count), cancellation);
        }
    }
}
