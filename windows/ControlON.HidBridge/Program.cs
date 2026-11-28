using System.Diagnostics;
using System.Net;
using System.Net.Sockets;
using System.Security.Principal;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;
using ControlON.Windows;

internal static class Program
{
    private static readonly object OutputLock = new();
    private static TextWriter _output = Console.Out;

    private static int Main(string[] args)
    {
        TcpClient? tcp = null;
        TextReader input = Console.In;
        try
        {
            var bridgePort = GetArg(args, "--bridge-port");
            var bridgeToken = GetArg(args, "--bridge-token");
            if (!string.IsNullOrWhiteSpace(bridgePort) && int.TryParse(bridgePort, out var port))
            {
                tcp = new TcpClient { NoDelay = true };
                tcp.Connect(IPAddress.Loopback, port);
                var stream = tcp.GetStream();
                input = new StreamReader(stream, new UTF8Encoding(false), leaveOpen: true);
                _output = new StreamWriter(stream, new UTF8Encoding(false), leaveOpen: true) { AutoFlush = true };
                if (!string.IsNullOrEmpty(bridgeToken))
                {
                    lock (OutputLock)
                    {
                        _output.WriteLine(bridgeToken);
                        _output.Flush();
                    }
                }
            }

            RunLoop(input);
            return 0;
        }
        catch (Exception error)
        {
            try { Write(new BridgeResponse("error", Message: error.Message)); } catch { }
            return 1;
        }
        finally
        {
            tcp?.Dispose();
        }
    }

    private static string? GetArg(string[] args, string flag)
    {
        for (var i = 0; i + 1 < args.Length; i++)
        {
            if (string.Equals(args[i], flag, StringComparison.OrdinalIgnoreCase))
                return args[i + 1];
        }
        return null;
    }

    private static bool IsElevated()
    {
        using var identity = WindowsIdentity.GetCurrent();
        return new WindowsPrincipal(identity).IsInRole(WindowsBuiltInRole.Administrator);
    }

    private static void EnsureFirewallRule(string? programPath)
    {
        if (string.IsNullOrWhiteSpace(programPath) || !File.Exists(programPath))
            return;
        using var process = Process.Start(new ProcessStartInfo
        {
            FileName = "netsh.exe",
            Arguments = $"advfirewall firewall delete rule name=\"ControlON Host\" & netsh.exe advfirewall firewall add rule name=\"ControlON Host\" dir=in action=allow program=\"{programPath}\" enable=yes profile=any",
            CreateNoWindow = true,
            UseShellExecute = false,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
        });
        process?.WaitForExit(4000);
    }

    private static void RunLoop(TextReader input)
    {
        using var host = new HidMaestroPadHost();
        var initialized = false;
        host.RumbleReceived += feedback => Write(new BridgeResponse(
            "rumble", Slot: feedback.PlayerSlot,
            Low: feedback.LowFrequency, High: feedback.HighFrequency));

        Write(new BridgeResponse("ready", Elevated: IsElevated()));

        while (input.ReadLine() is { } line)
        {
            try
            {
                using var document = JsonDocument.Parse(line);
                var root = document.RootElement;
                var type = root.GetProperty("type").GetString();
                switch (type)
                {
                    case "init":
                        if (!initialized)
                        {
                            host.Initialize();
                            initialized = true;
                            Write(new BridgeResponse("initialized", Elevated: IsElevated()));
                        }
                        if (root.TryGetProperty("program", out var prog) && prog.ValueKind == JsonValueKind.String)
                            EnsureFirewallRule(prog.GetString());
                        break;
                    case "connect":
                        if (!initialized)
                        {
                            host.Initialize();
                            initialized = true;
                            Write(new BridgeResponse("initialized", Elevated: IsElevated()));
                        }
                        var connectSlot = root.GetProperty("slot").GetInt32();
                        host.ConnectPlayer(
                            connectSlot,
                            root.GetProperty("phoneId").GetString() ?? throw new InvalidDataException("Phone ID is required."));
                        Write(new BridgeResponse("connected", Slot: connectSlot));
                        break;
                    case "input":
                        host.Submit(root.GetProperty("slot").GetInt32(), new GamepadFrame(
                            root.GetProperty("buttons").GetUInt32(),
                            root.GetProperty("leftX").GetInt16(),
                            root.GetProperty("leftY").GetInt16(),
                            root.GetProperty("rightX").GetInt16(),
                            root.GetProperty("rightY").GetInt16(),
                            root.GetProperty("leftTrigger").GetUInt16(),
                            root.GetProperty("rightTrigger").GetUInt16()));
                        break;
                    case "disconnect":
                        var disconnectSlot = root.GetProperty("slot").GetInt32();
                        host.DisconnectPlayer(disconnectSlot);
                        Write(new BridgeResponse("disconnected", Slot: disconnectSlot));
                        break;
                    case "quit":
                        return;
                    default:
                        throw new InvalidDataException("Unknown bridge command.");
                }
            }
            catch (Exception error)
            {
                Write(new BridgeResponse("error", Message: error.Message));
            }
        }
    }

    private static void Write(BridgeResponse message)
    {
        lock (OutputLock)
        {
            _output.WriteLine(JsonSerializer.Serialize(message, BridgeJsonContext.Default.BridgeResponse));
            _output.Flush();
        }
    }
}

internal sealed record BridgeResponse(
    string Type,
    string? Message = null,
    int? Slot = null,
    ushort? Low = null,
    ushort? High = null,
    bool? Elevated = null);

[JsonSourceGenerationOptions(GenerationMode = JsonSourceGenerationMode.Serialization, PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase)]
[JsonSerializable(typeof(BridgeResponse))]
internal partial class BridgeJsonContext : JsonSerializerContext { }
