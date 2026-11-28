using System.Text.Json;
using System.Text.Json.Serialization;
using ControlON.Windows;

internal static class Program
{
    private static readonly object OutputLock = new();
    private static int Main()
    {
        using var host = new HidMaestroPadHost();
        var initialized = false;
        host.RumbleReceived += feedback => Write(new BridgeResponse(
            "rumble", Slot: feedback.PlayerSlot,
            Low: feedback.LowFrequency, High: feedback.HighFrequency));

        // Keep the companion idle at sign-in. HIDMaestro loads and installs
        // only when the first phone actually connects.
        Write(new BridgeResponse("ready"));

        while (Console.ReadLine() is { } line)
        {
            try
            {
                using var document = JsonDocument.Parse(line);
                var root = document.RootElement;
                var type = root.GetProperty("type").GetString();
                switch (type)
                {
                    case "connect":
                        if (!initialized)
                        {
                            host.Initialize();
                            initialized = true;
                            Write(new BridgeResponse("initialized"));
                        }
                        host.ConnectPlayer(
                            root.GetProperty("slot").GetInt32(),
                            root.GetProperty("phoneId").GetString() ?? throw new InvalidDataException("Phone ID is required."));
                        Write(new BridgeResponse("connected", Slot: root.GetProperty("slot").GetInt32()));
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
                        host.DisconnectPlayer(root.GetProperty("slot").GetInt32());
                        Write(new BridgeResponse("disconnected", Slot: root.GetProperty("slot").GetInt32()));
                        break;
                    case "quit":
                        return 0;
                    default:
                        throw new InvalidDataException("Unknown bridge command.");
                }
            }
            catch (Exception error)
            {
                Write(new BridgeResponse("error", Message: error.Message));
            }
        }

        return 0;
    }

    private static void Write(BridgeResponse message)
    {
        lock (OutputLock)
        {
            Console.WriteLine(JsonSerializer.Serialize(message, BridgeJsonContext.Default.BridgeResponse));
            Console.Out.Flush();
        }
    }
}

internal sealed record BridgeResponse(
    string Type,
    string? Message = null,
    int? Slot = null,
    ushort? Low = null,
    ushort? High = null);

[JsonSourceGenerationOptions(GenerationMode = JsonSourceGenerationMode.Serialization, PropertyNamingPolicy = JsonKnownNamingPolicy.CamelCase)]
[JsonSerializable(typeof(BridgeResponse))]
internal partial class BridgeJsonContext : JsonSerializerContext { }
