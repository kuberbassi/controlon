using Nefarius.ViGEm.Client;
using Nefarius.ViGEm.Client.Targets;
using Nefarius.ViGEm.Client.Targets.Xbox360;

namespace ControlON.Windows;

/// <summary>
/// Owns one ViGEmBus Xbox 360 virtual controller per player slot.
/// Drop-in replacement for HidMaestroPadHost — same public API.
/// </summary>
public sealed class ViGEmPadHost : IDisposable
{
    private readonly ViGEmClient _client = new();
    private readonly object _slotsLock = new();
    private readonly Dictionary<int, PadSlot> _slots = new();
    private bool _disposed;

    /// <summary>Raised when a game sends rumble to a slot.</summary>
    public event Action<RumbleFeedback>? RumbleReceived;

    /// <summary>No-op — ViGEmBus installs its own WHQL-signed driver separately.</summary>
    public void Initialize(bool installDriver = true) { }

    /// <summary>Create or reuse a virtual Xbox 360 pad for the given slot.</summary>
    public void ConnectPlayer(int playerSlot, string stablePhoneKey)
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
        if ((uint)playerSlot >= 4) throw new ArgumentOutOfRangeException(nameof(playerSlot));

        lock (_slotsLock)
        {
            if (_slots.TryGetValue(playerSlot, out var existing))
            {
                if (string.Equals(existing.PhoneKey, stablePhoneKey, StringComparison.Ordinal))
                {
                    existing.Reset();
                    return;
                }
                _slots.Remove(playerSlot);
                existing.Dispose();
            }

            var pad = _client.CreateXbox360Controller();
            pad.Connect();
            var slot = new PadSlot(stablePhoneKey, pad);
            slot.RumbleFired += (low, high) => RumbleReceived?.Invoke(new RumbleFeedback(playerSlot, low, high));
            _slots[playerSlot] = slot;
        }
    }

    /// <summary>Push one frame of phone input to the virtual pad.</summary>
    public void Submit(int playerSlot, GamepadFrame frame)
    {
        PadSlot slot;
        lock (_slotsLock)
        {
            ObjectDisposedException.ThrowIf(_disposed, this);
            if (!_slots.TryGetValue(playerSlot, out slot!))
                throw new InvalidOperationException($"Player {playerSlot + 1} is not connected.");
        }
        slot.Submit(frame);
    }

    /// <summary>Release a pad when the phone disconnects.</summary>
    public void DisconnectPlayer(int playerSlot)
    {
        PadSlot? slot;
        lock (_slotsLock)
        {
            if (!_slots.Remove(playerSlot, out slot)) return;
        }
        slot.Dispose();
    }

    public int ConnectedCount { get { lock (_slotsLock) return _slots.Count; } }

    public void Dispose()
    {
        PadSlot[] slots;
        lock (_slotsLock)
        {
            if (_disposed) return;
            _disposed = true;
            slots = _slots.Values.ToArray();
            _slots.Clear();
        }
        foreach (var s in slots) s.Dispose();
        _client.Dispose();
    }

    // ── inner slot ────────────────────────────────────────────────────────

    private sealed class PadSlot : IDisposable
    {
        private readonly IXbox360Controller _pad;
        public string PhoneKey { get; }

        public event Action<ushort, ushort>? RumbleFired;

        public PadSlot(string phoneKey, IXbox360Controller pad)
        {
            PhoneKey = phoneKey;
            _pad = pad;
            _pad.FeedbackReceived += OnFeedback;
        }

        private void OnFeedback(object? sender, Xbox360FeedbackReceivedEventArgs e)
        {
            RumbleFired?.Invoke((ushort)(e.LargeMotor * 257), (ushort)(e.SmallMotor * 257));
        }

        public void Reset()
        {
            _pad.ResetReport();
            _pad.SubmitReport();
        }

        public void Submit(GamepadFrame frame)
        {
            _pad.SetAxisValue(Xbox360Axis.LeftThumbX,  frame.LeftX);
            _pad.SetAxisValue(Xbox360Axis.LeftThumbY,  frame.LeftY);
            _pad.SetAxisValue(Xbox360Axis.RightThumbX, frame.RightX);
            _pad.SetAxisValue(Xbox360Axis.RightThumbY, frame.RightY);
            _pad.SetSliderValue(Xbox360Slider.LeftTrigger,  (byte)(frame.LeftTrigger  >> 8));
            _pad.SetSliderValue(Xbox360Slider.RightTrigger, (byte)(frame.RightTrigger >> 8));

            // Map ControlON button bits → ViGEm Xbox360Button flags
            var b = frame.Buttons;
            void Set(Xbox360Button btn, bool on) => _pad.SetButtonState(btn, on);
            Set(Xbox360Button.A,           (b & 0x001) != 0);
            Set(Xbox360Button.B,           (b & 0x002) != 0);
            Set(Xbox360Button.X,           (b & 0x004) != 0);
            Set(Xbox360Button.Y,           (b & 0x008) != 0);
            Set(Xbox360Button.LeftShoulder, (b & 0x010) != 0);
            Set(Xbox360Button.RightShoulder,(b & 0x020) != 0);
            Set(Xbox360Button.Back,         (b & 0x040) != 0);
            Set(Xbox360Button.Start,        (b & 0x080) != 0);
            Set(Xbox360Button.LeftThumb,    (b & 0x100) != 0);
            Set(Xbox360Button.RightThumb,   (b & 0x200) != 0);
            Set(Xbox360Button.Guide,        (b & 0x400) != 0);
            Set(Xbox360Button.Up,          (b & 0x800) != 0);
            Set(Xbox360Button.Down,        (b & 0x1000) != 0);
            Set(Xbox360Button.Left,        (b & 0x2000) != 0);
            Set(Xbox360Button.Right,       (b & 0x4000) != 0);

            _pad.SubmitReport();
        }

        public void Dispose()
        {
            _pad.FeedbackReceived -= OnFeedback;
            _pad.Disconnect();
        }
    }
}

// ── shared records (unchanged API) ────────────────────────────────────────

public readonly record struct GamepadFrame(
    uint Buttons,
    short LeftX,
    short LeftY,
    short RightX,
    short RightY,
    ushort LeftTrigger,
    ushort RightTrigger);

public readonly record struct RumbleFeedback(int PlayerSlot, ushort LowFrequency, ushort HighFrequency);

public static class ControlOnButtons
{
    public const uint A           = 1 << 0;
    public const uint B           = 1 << 1;
    public const uint X           = 1 << 2;
    public const uint Y           = 1 << 3;
    public const uint LeftBumper  = 1 << 4;
    public const uint RightBumper = 1 << 5;
    public const uint Back        = 1 << 6;
    public const uint Start       = 1 << 7;
    public const uint LeftStick   = 1 << 8;
    public const uint RightStick  = 1 << 9;
    public const uint Guide       = 1 << 10;
    public const uint DpadUp      = 1 << 11;
    public const uint DpadDown    = 1 << 12;
    public const uint DpadLeft    = 1 << 13;
    public const uint DpadRight   = 1 << 14;
}
