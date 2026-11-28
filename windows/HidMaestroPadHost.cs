using HIDMaestro;

namespace ControlON.Windows;

/// <summary>
/// Owns one HIDMaestro device for each assigned player slot. The transport
/// layer sends states to a slot and receives feedback tagged with that same
/// slot, so two phones never contend for a single virtual controller.
/// </summary>
public sealed class HidMaestroPadHost : IDisposable
{
    private const uint DpadMask =
        ControlOnButtons.DpadUp |
        ControlOnButtons.DpadDown |
        ControlOnButtons.DpadLeft |
        ControlOnButtons.DpadRight;

    private readonly HMContext _context = new();
    private readonly object _slotsLock = new();
    private readonly Dictionary<int, PadSlot> _slots = new();
    private readonly string _profileId;
    private HMProfile? _profile;
    private bool _disposed;

    public HidMaestroPadHost(string profileId = "xbox-360-wired")
    {
        _profileId = profileId;
    }

    /// <summary>Raised for game-originated vibration on a specific player pad.</summary>
    public event Action<RumbleFeedback>? RumbleReceived;

    /// <summary>Install/update the HIDMaestro backend. This may require an
    /// elevated process the first time the virtual controller driver is used.</summary>
    public void Initialize(bool installDriver = true)
    {
        ThrowIfDisposed();
        _context.LoadDefaultProfiles();
        _profile = _context.GetProfile(_profileId)
            ?? throw new InvalidOperationException($"HIDMaestro profile '{_profileId}' is missing.");
        if (installDriver)
            _context.InstallDriver();
    }

    /// <summary>Create a virtual gamepad for a paired phone's reserved player slot.</summary>
    public void ConnectPlayer(int playerSlot, string stablePhoneKey)
    {
        ThrowIfDisposed();
        if ((uint)playerSlot >= 4)
            throw new ArgumentOutOfRangeException(nameof(playerSlot), "HIDMaestro supports slots 0 through 3 here.");
        if (string.IsNullOrWhiteSpace(stablePhoneKey))
            throw new ArgumentException("A stable paired-phone key is required.", nameof(stablePhoneKey));

        PadSlot? toDispose = null;
        lock (_slotsLock)
        {
            if (_slots.TryGetValue(playerSlot, out var existing))
            {
                if (string.Equals(existing.PhoneKey, stablePhoneKey, StringComparison.Ordinal))
                {
                    lock (existing.Sync)
                    {
                        existing.State.Buttons = HMButton.None;
                        existing.State.Hat = HMHat.None;
                        foreach (var axis in existing.State.Axes!.Keys.ToArray())
                            existing.State.Axes[axis] = IsStickAxis(existing, axis) ? 0.5f : 0f;
                        existing.Controller.SubmitState(in existing.State);
                    }
                    return;
                }
                _slots.Remove(playerSlot);
                toDispose = existing;
            }
        }
        toDispose?.Dispose();

        lock (_slotsLock)
        {
            if (_slots.ContainsKey(playerSlot))
                throw new InvalidOperationException($"Player {playerSlot + 1} already has a live controller.");

            var profile = _profile
                ?? throw new InvalidOperationException("Call Initialize before connecting phones.");
            var controller = _context.CreateControllerAt(playerSlot, profile, $"controlon:{stablePhoneKey}");
            var slot = new PadSlot(playerSlot, stablePhoneKey, controller, profile);
            controller.OutputReceived += slot.OutputHandler;
            controller.OutputDecoded += slot.DecodedHandler;
            slot.RumbleReceived = feedback => RaiseRumble(feedback);
            _slots.Add(playerSlot, slot);
        }
    }

    /// <summary>Submit one phone's latest complete state to its own pad.</summary>
    public void Submit(int playerSlot, GamepadFrame frame)
    {
        PadSlot slot;
        lock (_slotsLock)
        {
            ThrowIfDisposed();
            if (!_slots.TryGetValue(playerSlot, out slot!))
                throw new InvalidOperationException($"Player {playerSlot + 1} is not connected.");
        }

        lock (slot.Sync)
        {
            slot.State.Buttons = (HMButton)(frame.Buttons & ~DpadMask);
            slot.State.Hat = ToHat(frame.Buttons);
            UpdateAxes(slot, frame);
            slot.Controller.SubmitState(in slot.State);
        }
    }

    /// <summary>Release all controls before removing a disconnected phone's pad.</summary>
    public void DisconnectPlayer(int playerSlot)
    {
        PadSlot? slot;
        lock (_slotsLock)
        {
            ThrowIfDisposed();
            if (!_slots.Remove(playerSlot, out slot))
                return;
        }

        lock (slot.Sync)
        {
            slot.State.Buttons = HMButton.None;
            slot.State.Hat = HMHat.None;
            foreach (var axis in slot.State.Axes!.Keys.ToArray())
                slot.State.Axes[axis] = IsStickAxis(slot, axis) ? 0.5f : 0f;
            slot.Controller.SubmitState(in slot.State);
        }
        slot.Dispose();
    }

    public int ConnectedCount
    {
        get { lock (_slotsLock) return _slots.Count; }
    }

    public void Dispose()
    {
        PadSlot[] slots;
        lock (_slotsLock)
        {
            if (_disposed)
                return;
            _disposed = true;
            slots = _slots.Values.ToArray();
            _slots.Clear();
        }

        foreach (var slot in slots)
            slot.Dispose();
        _context.Dispose();
    }

    private void UpdateAxes(PadSlot slot, GamepadFrame frame)
    {
        var axes = slot.State.Axes!;
        var sticks = slot.Profile.Sticks;
        if (sticks.Count > 0)
        {
            axes[sticks[0].XAxis] = ToSignedAxis(frame.LeftX, invert: false);
            if (sticks[0].YAxis != HMAxis.None)
                axes[sticks[0].YAxis] = ToSignedAxis(frame.LeftY, invert: true);
        }
        if (sticks.Count > 1)
        {
            axes[sticks[1].XAxis] = ToSignedAxis(frame.RightX, invert: false);
            if (sticks[1].YAxis != HMAxis.None)
                axes[sticks[1].YAxis] = ToSignedAxis(frame.RightY, invert: true);
        }
        if (sticks.Count == 0)
        {
            axes[HMAxis.X] = ToSignedAxis(frame.LeftX, invert: false);
            axes[HMAxis.Y] = ToSignedAxis(frame.LeftY, invert: true);
            axes[HMAxis.Rx] = ToSignedAxis(frame.RightX, invert: false);
            axes[HMAxis.Ry] = ToSignedAxis(frame.RightY, invert: true);
        }

        var triggers = slot.Profile.Triggers;
        if (triggers.Count > 0 && !IsStickAxis(slot, triggers[0].Axis))
            axes[triggers[0].Axis] = ToTrigger(frame.LeftTrigger);
        else if (triggers.Count == 0)
        {
            if (!IsStickAxis(slot, HMAxis.Z))
                axes[HMAxis.Z] = ToTrigger(frame.LeftTrigger);
        }

        if (triggers.Count > 1 && !IsStickAxis(slot, triggers[1].Axis))
            axes[triggers[1].Axis] = ToTrigger(frame.RightTrigger);
        else if (triggers.Count == 0)
        {
            if (!IsStickAxis(slot, HMAxis.Rz))
                axes[HMAxis.Rz] = ToTrigger(frame.RightTrigger);
        }
    }

    private static bool IsStickAxis(PadSlot slot, HMAxis axis) =>
        slot.Profile.Sticks.Any(stick => stick.XAxis == axis || stick.YAxis == axis);

    // HIDMaestro follows HID axis convention (0.0 = top/left, 0.5 = center, 1.0 = bottom/right)
    // and inverts Y internally for XInput (where +32767 is up).
    private static float ToSignedAxis(short value, bool invert)
    {
        if (value == 0)
            return 0.5f;
        var scaled = Math.Clamp(value / 32767.0f, -1f, 1f);
        var centered = invert ? (0.5f - 0.5f * scaled) : (0.5f + 0.5f * scaled);
        return Math.Clamp(centered, 0f, 1f);
    }

    private static float ToTrigger(ushort value) => value / (float)ushort.MaxValue;

    private static HMHat ToHat(uint buttons)
    {
        var up = (buttons & ControlOnButtons.DpadUp) != 0;
        var down = (buttons & ControlOnButtons.DpadDown) != 0;
        var left = (buttons & ControlOnButtons.DpadLeft) != 0;
        var right = (buttons & ControlOnButtons.DpadRight) != 0;

        if (up && !down)
            return left ? HMHat.NorthWest : right ? HMHat.NorthEast : HMHat.North;
        if (down && !up)
            return left ? HMHat.SouthWest : right ? HMHat.SouthEast : HMHat.South;
        if (left && !right) return HMHat.West;
        if (right && !left) return HMHat.East;
        return HMHat.None;
    }

    private void RaiseRumble(RumbleFeedback feedback)
    {
        try { RumbleReceived?.Invoke(feedback); }
        catch { /* A subscriber must not terminate HIDMaestro's output reader. */ }
    }

    private void ThrowIfDisposed()
    {
        ObjectDisposedException.ThrowIf(_disposed, this);
    }

    private sealed class PadSlot : IDisposable
    {
        public PadSlot(int slot, string phoneKey, HMController controller, HMProfile profile)
        {
            Slot = slot;
            PhoneKey = phoneKey;
            Controller = controller;
            Profile = profile;
            State.Axes = new Dictionary<HMAxis, float>();
            foreach (var stick in profile.Sticks)
            {
                State.Axes[stick.XAxis] = 0.5f;
                if (stick.YAxis != HMAxis.None)
                    State.Axes[stick.YAxis] = 0.5f;
            }
            if (profile.Sticks.Count == 0)
            {
                State.Axes[HMAxis.X] = 0.5f;
                State.Axes[HMAxis.Y] = 0.5f;
                State.Axes[HMAxis.Rx] = 0.5f;
                State.Axes[HMAxis.Ry] = 0.5f;
            }
            foreach (var trigger in profile.Triggers)
                State.Axes.TryAdd(trigger.Axis, 0f);
            if (profile.Triggers.Count == 0)
            {
                State.Axes.TryAdd(HMAxis.Z, 0f);
                State.Axes.TryAdd(HMAxis.Rz, 0f);
            }

            OutputHandler = OnOutput;
            DecodedHandler = OnDecodedOutput;
        }

        public int Slot { get; }
        public string PhoneKey { get; }
        public HMController Controller { get; }
        public HMProfile Profile { get; }
        public object Sync { get; } = new();
        public HMGamepadState State;
        public Action<HMController, HMOutputPacket> OutputHandler { get; }
        public EventHandler<HMOutputDecodedEventArgs> DecodedHandler { get; }
        public Action<RumbleFeedback>? RumbleReceived { get; set; }

        private void OnOutput(HMController _, HMOutputPacket packet)
        {
            if (packet.Source != HMOutputSource.XInput || packet.Data.Length < 4)
                return;
            var data = packet.Data.Span;
            RumbleReceived?.Invoke(new RumbleFeedback(
                Slot,
                (ushort)(data[2] * 257),
                (ushort)(data[3] * 257)));
        }

        private void OnDecodedOutput(object? _, HMOutputDecodedEventArgs args)
        {
            if (!TryMotor(args.Fields, "leftMotor", out var low) ||
                !TryMotor(args.Fields, "rightMotor", out var high))
                return;
            RumbleReceived?.Invoke(new RumbleFeedback(Slot, low, high));
        }

        public void Dispose()
        {
            Controller.OutputReceived -= OutputHandler;
            Controller.OutputDecoded -= DecodedHandler;
            Controller.Dispose();
        }

        private static bool TryMotor(IReadOnlyDictionary<string, object> fields, string key, out ushort value)
        {
            value = 0;
            if (!fields.TryGetValue(key, out var raw) || raw is null)
                return false;
            switch (raw)
            {
                case byte b: value = (ushort)(b * 257); return true;
                case ushort u: value = u; return true;
                case float f: value = (ushort)Math.Round(Math.Clamp(f, 0f, 1f) * ushort.MaxValue); return true;
                case double d: value = (ushort)Math.Round(Math.Clamp(d, 0d, 1d) * ushort.MaxValue); return true;
                default: return false;
            }
        }
    }
}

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
    public const uint A = 1 << 0;
    public const uint B = 1 << 1;
    public const uint X = 1 << 2;
    public const uint Y = 1 << 3;
    public const uint LeftBumper = 1 << 4;
    public const uint RightBumper = 1 << 5;
    public const uint Back = 1 << 6;
    public const uint Start = 1 << 7;
    public const uint LeftStick = 1 << 8;
    public const uint RightStick = 1 << 9;
    public const uint Guide = 1 << 10;
    public const uint DpadUp = 1 << 11;
    public const uint DpadDown = 1 << 12;
    public const uint DpadLeft = 1 << 13;
    public const uint DpadRight = 1 << 14;
}
