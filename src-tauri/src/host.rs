use crate::secret_store;
use controlon_core::{
    peer::{HostPeer, PeerEvent},
    secure_session::derive_device_secret,
    ControllerRouter, GamepadState, PhoneId, Rumble, SlotId,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 39137;
const PAIRING_LIFETIME: Duration = Duration::from_secs(120);
const INPUT_TIMEOUT: Duration = Duration::from_millis(750);
const MAX_CONNECTION_ATTEMPTS: usize = 8;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ControllerStatus {
    pub slot: usize,
    pub phone_id: Option<String>,
    pub name: Option<String>,
    pub connected: bool,
    pub input_frames: u64,
    pub rejected_frames: u64,
    pub rumble_packets: u64,
    pub last_input_age_ms: Option<u64>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostStatus {
    pub listening: bool,
    pub address: String,
    pub port: u16,
    pub driver: String,
    pub paired_count: usize,
    pub connected_count: usize,
    pub controllers: Vec<ControllerStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInfo {
    pub code: String,
    pub address: String,
    pub port: u16,
    pub expires_in_seconds: u64,
}

struct PendingPairing {
    code: [u8; 32],
    expires_at: Instant,
}

struct LiveRoute {
    session: controlon_core::SessionId,
    slot: usize,
    rumble: Sender<Rumble>,
    cancel: Sender<()>,
}

struct HostData {
    router: ControllerRouter,
    secrets: HashMap<PhoneId, [u8; 32]>,
    pending_pairing: Option<PendingPairing>,
    live: HashMap<PhoneId, LiveRoute>,
}

#[derive(Serialize, Deserialize)]
struct StoredSecrets {
    format_version: u16,
    entries: Vec<StoredSecret>,
}

#[derive(Serialize, Deserialize)]
struct StoredSecret {
    phone: PhoneId,
    secret: [u8; 32],
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BridgeResponse {
    #[serde(rename = "type")]
    kind: String,
    slot: Option<usize>,
    low: Option<u16>,
    high: Option<u16>,
    message: Option<String>,
}

enum BridgeEvent {
    Rumble { slot: usize, low: u16, high: u16 },
}

#[derive(Default)]
struct BridgeState {
    ready: bool,
    initialized: bool,
    error: Option<String>,
    connected: HashSet<usize>,
}

struct BridgeClient {
    state: Arc<(Mutex<BridgeState>, Condvar)>,
    stdin: Mutex<Option<ChildStdin>>,
    child: Mutex<Option<Child>>,
}

impl BridgeClient {
    fn start(path: &Path) -> (Arc<Self>, Receiver<BridgeEvent>) {
        let (events_tx, events_rx) = mpsc::channel();
        let state = Arc::new((Mutex::new(BridgeState::default()), Condvar::new()));
        let client = Arc::new(Self {
            state: state.clone(),
            stdin: Mutex::new(None),
            child: Mutex::new(None),
        });

        let mut command = Command::new(path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let spawned = command.spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                state.0.lock().unwrap().error =
                    Some(format!("HIDMaestro bridge could not start: {error}"));
                return (client, events_rx);
            }
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        *client.stdin.lock().unwrap() = stdin;
        *client.child.lock().unwrap() = Some(child);

        if let Some(stdout) = stdout {
            let state = state.clone();
            thread::Builder::new()
                .name("controlon-hid-status".into())
                .spawn(move || {
                    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                        let Ok(message) = serde_json::from_str::<BridgeResponse>(&line) else {
                            continue;
                        };
                        let (lock, changed) = &*state;
                        let mut bridge = lock.lock().unwrap();
                        match message.kind.as_str() {
                            "ready" => {
                                bridge.ready = true;
                                bridge.error = None;
                            }
                            "initialized" => bridge.initialized = true,
                            "connected" => {
                                if let Some(slot) = message.slot {
                                    bridge.connected.insert(slot);
                                }
                            }
                            "disconnected" => {
                                if let Some(slot) = message.slot {
                                    bridge.connected.remove(&slot);
                                }
                            }
                            "error" => bridge.error = message.message,
                            "rumble" => {
                                if let (Some(slot), Some(low), Some(high)) =
                                    (message.slot, message.low, message.high)
                                {
                                    let _ = events_tx.send(BridgeEvent::Rumble { slot, low, high });
                                }
                            }
                            _ => {}
                        }
                        changed.notify_all();
                    }
                    let (lock, changed) = &*state;
                    let mut bridge = lock.lock().unwrap();
                    bridge.ready = false;
                    if bridge.error.is_none() {
                        bridge.error = Some("HIDMaestro bridge stopped.".into());
                    }
                    changed.notify_all();
                })
                .ok();
        }
        (client, events_rx)
    }

    fn status(&self) -> String {
        let state = self.state.0.lock().unwrap();
        if let Some(error) = &state.error {
            return error.clone();
        }
        if !state.ready {
            return "Starting HID bridge…".into();
        }
        if !state.connected.is_empty() {
            return "HIDMaestro active".into();
        }
        if state.initialized {
            "HIDMaestro ready · idle".into()
        } else {
            "HID bridge ready · starts on connect".into()
        }
    }

    fn wait_ready(&self, timeout: Duration) -> Result<(), String> {
        let (lock, changed) = &*self.state;
        let state = lock.lock().unwrap();
        let (state, _) = changed
            .wait_timeout_while(state, timeout, |current| {
                !current.ready && current.error.is_none()
            })
            .unwrap();
        if state.ready {
            Ok(())
        } else {
            Err(state
                .error
                .clone()
                .unwrap_or_else(|| "HIDMaestro is not ready yet.".into()))
        }
    }

    fn send(&self, command: serde_json::Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(&command).map_err(|error| error.to_string())?;
        let mut stdin = self.stdin.lock().unwrap();
        let input = stdin.as_mut().ok_or_else(|| self.status())?;
        input
            .write_all(&bytes)
            .and_then(|_| input.write_all(b"\n"))
            .and_then(|_| input.flush())
            .map_err(|error| format!("Could not send a gamepad command: {error}"))
    }

    fn connect_player(&self, slot: usize, phone_id: &str) -> Result<(), String> {
        self.wait_ready(Duration::from_secs(20))?;
        {
            let (lock, changed) = &*self.state;
            let mut state = lock.lock().unwrap();
            state.error = None;
            let _ = changed;
        }
        self.send(json!({"type":"connect", "slot":slot, "phoneId":phone_id}))?;
        let (lock, changed) = &*self.state;
        let state = lock.lock().unwrap();
        let (state, _) = changed
            .wait_timeout_while(state, Duration::from_secs(10), |s| {
                !s.connected.contains(&slot) && s.error.is_none()
            })
            .unwrap();
        if state.connected.contains(&slot) {
            Ok(())
        } else {
            Err(state
                .error
                .clone()
                .unwrap_or_else(|| "The virtual gamepad did not connect.".into()))
        }
    }

    fn submit(&self, slot: usize, gamepad: GamepadState) {
        if self.state.0.lock().unwrap().connected.contains(&slot) {
            let _ = self.send(json!({
                "type":"input", "slot":slot, "buttons":gamepad.buttons,
                "leftX":gamepad.left_x, "leftY":gamepad.left_y,
                "rightX":gamepad.right_x, "rightY":gamepad.right_y,
                "leftTrigger":gamepad.left_trigger, "rightTrigger":gamepad.right_trigger
            }));
        }
    }

    fn disconnect_player(&self, slot: usize) {
        let connected = self.state.0.lock().unwrap().connected.contains(&slot);
        if connected {
            let _ = self.send(json!({"type":"disconnect", "slot":slot}));
        }
    }
}

impl Drop for BridgeClient {
    fn drop(&mut self) {
        if let Some(mut input) = self.stdin.lock().ok().and_then(|mut stdin| stdin.take()) {
            let _ = input.write_all(b"{\"type\":\"quit\"}\n");
            let _ = input.flush();
        }
        if let Some(mut child) = self.child.lock().ok().and_then(|mut child| child.take()) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

pub struct HostService {
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    address: String,
}

impl HostService {
    pub fn start(data_dir: PathBuf, bridge_exe: PathBuf) -> Result<Self, String> {
        fs::create_dir_all(&data_dir)
            .map_err(|error| format!("Could not open ControlON data folder: {error}"))?;
        let pairings_file = data_dir.join("pairings.json");
        let secrets_file = data_dir.join("paired-phones.dpapi");
        let (router, secrets) = load_stored_state(&pairings_file, &secrets_file)?;
        let data = Arc::new(Mutex::new(HostData {
            router,
            secrets,
            pending_pairing: None,
            live: HashMap::new(),
        }));
        let (bridge, events) = BridgeClient::start(&bridge_exe);
        dispatch_rumble_events(events, data.clone());

        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .map_err(|error| format!("ControlON could not listen on port {PORT}: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("Could not configure the local network listener: {error}"))?;
        let address = local_ipv4();
        run_listener(
            listener,
            data.clone(),
            bridge.clone(),
            pairings_file.clone(),
            secrets_file.clone(),
        );
        run_watchdog(data.clone(), bridge.clone());

        Ok(Self {
            data,
            bridge,
            address,
        })
    }

    pub fn status(&self) -> HostStatus {
        let state = self.data.lock().unwrap();
        let mut paired_count = 0;
        let controllers = (0..controlon_core::MAX_CONTROLLERS)
            .map(|index| {
                let slot = SlotId::new(index).expect("slot range is bounded");
                let status = state.router.status(slot);
                if status.phone.is_some() {
                    paired_count += 1;
                }
                ControllerStatus {
                    slot: index,
                    phone_id: status.phone.map(|phone| encode_hex(&phone.0)),
                    name: status.display_name,
                    connected: status.connected,
                    input_frames: status.accepted_frames,
                    rejected_frames: status.rejected_frames,
                    rumble_packets: status.rumble_packets,
                    last_input_age_ms: status
                        .last_seen_ms
                        .map(|last| monotonic_ms().saturating_sub(last)),
                }
            })
            .collect::<Vec<_>>();
        HostStatus {
            listening: true,
            address: self.address.clone(),
            port: PORT,
            driver: self.bridge.status(),
            paired_count,
            connected_count: state.router.connected_count(),
            controllers,
        }
    }

    pub fn start_pairing(&self) -> Result<PairingInfo, String> {
        let mut code = [0u8; 32];
        getrandom::fill(&mut code)
            .map_err(|error| format!("Could not generate a secure pairing code: {error}"))?;
        self.data.lock().unwrap().pending_pairing = Some(PendingPairing {
            code,
            expires_at: Instant::now() + PAIRING_LIFETIME,
        });
        Ok(PairingInfo {
            code: encode_hex(&code),
            address: self.address.clone(),
            port: PORT,
            expires_in_seconds: PAIRING_LIFETIME.as_secs(),
        })
    }
}

fn load_stored_state(
    pairings_file: &Path,
    secrets_file: &Path,
) -> Result<(ControllerRouter, HashMap<PhoneId, [u8; 32]>), String> {
    let router = if pairings_file.exists() {
        let json = fs::read_to_string(pairings_file)
            .map_err(|error| format!("Could not read paired phones: {error}"))?;
        let snapshot = controlon_core::PairingSnapshot::from_json(&json)
            .map_err(|error| format!("Paired-phone data is invalid: {error}"))?;
        ControllerRouter::from_snapshot(snapshot)
            .map_err(|error| format!("Paired-phone slots are invalid: {error:?}"))?
    } else {
        ControllerRouter::default()
    };
    let secrets = if secrets_file.exists() {
        let bytes = secret_store::read_protected(secrets_file)?;
        let stored: StoredSecrets = serde_json::from_slice(&bytes)
            .map_err(|error| format!("Protected phone-key data is invalid: {error}"))?;
        if stored.format_version != 1 {
            return Err("This paired-phone key store version is not supported.".into());
        }
        stored
            .entries
            .into_iter()
            .map(|entry| (entry.phone, entry.secret))
            .collect()
    } else {
        HashMap::new()
    };
    Ok((router, secrets))
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<(), String> {
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, data)
        .map_err(|error| format!("Could not save paired phones: {error}"))?;
    fs::rename(&temporary, path)
        .map_err(|error| format!("Could not replace paired-phone list: {error}"))
}

fn dispatch_rumble_events(events: Receiver<BridgeEvent>, data: Arc<Mutex<HostData>>) {
    thread::Builder::new()
        .name("controlon-rumble-route".into())
        .spawn(move || {
            while let Ok(BridgeEvent::Rumble { slot, low, high }) = events.recv() {
                let state = data.lock().unwrap();
                if let Some(route) = state.live.values().find(|route| route.slot == slot) {
                    let _ = route.rumble.send(Rumble {
                        low_frequency: low,
                        high_frequency: high,
                    });
                }
            }
        })
        .ok();
}

fn run_listener(
    listener: TcpListener,
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    pairings_file: PathBuf,
    secrets_file: PathBuf,
) {
    thread::Builder::new()
        .name("controlon-lan-listener".into())
        .spawn(move || {
            let attempts = Arc::new(AtomicUsize::new(0));
            loop {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if attempts.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTION_ATTEMPTS {
                            attempts.fetch_sub(1, Ordering::Relaxed);
                            drop(stream);
                            continue;
                        }
                        let data = data.clone();
                        let bridge = bridge.clone();
                        let pairings_file = pairings_file.clone();
                        let secrets_file = secrets_file.clone();
                        let attempts = attempts.clone();
                        thread::Builder::new()
                            .name("controlon-phone-peer".into())
                            .spawn(move || {
                                handle_connection(
                                    stream,
                                    data,
                                    bridge,
                                    pairings_file,
                                    secrets_file,
                                );
                                attempts.fetch_sub(1, Ordering::Relaxed);
                            })
                            .ok();
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(30))
                    }
                    Err(_) => thread::sleep(Duration::from_millis(250)),
                }
            }
        })
        .ok();
}

fn handle_connection(
    mut stream: TcpStream,
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    pairings_file: PathBuf,
    secrets_file: PathBuf,
) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(8)));
    let result = (|| -> Result<(), String> {
        let mut host_nonce = [0; 32];
        getrandom::fill(&mut host_nonce).map_err(|error| error.to_string())?;
        stream
            .write_all(b"CON1")
            .and_then(|_| stream.write_all(&host_nonce))
            .map_err(|error| error.to_string())?;
        let mut phone_bytes = [0; 16];
        stream
            .read_exact(&mut phone_bytes)
            .map_err(|error| error.to_string())?;
        let phone = PhoneId(phone_bytes);
        let mut mode = [0; 1];
        stream
            .read_exact(&mut mode)
            .map_err(|error| error.to_string())?;
        if mode[0] > 1 {
            return Err("The phone sent an unsupported pairing mode.".into());
        }
        let newly_paired = mode[0] == 1;
        let mut phone_nonce = [0; 32];
        stream
            .read_exact(&mut phone_nonce)
            .map_err(|error| error.to_string())?;
        let first_packet = read_frame(&mut stream).map_err(|error| error.to_string())?;

        let (secret, created_pair) = {
            let mut state = data.lock().unwrap();
            if newly_paired {
                let pending = state
                    .pending_pairing
                    .as_ref()
                    .filter(|pair| Instant::now() < pair.expires_at)
                    .ok_or_else(|| {
                        "Pairing code expired. Create a new code on the PC.".to_owned()
                    })?;
                let secret = pending.code;
                let created = state.router.slot_for(phone).is_none();
                if created {
                    state
                        .router
                        .pair(phone, "Android phone", None)
                        .map_err(|error| format!("No player slot is available: {error:?}"))?;
                }
                (secret, created)
            } else {
                let secret = *state
                    .secrets
                    .get(&phone)
                    .ok_or_else(|| "This phone is not paired with this PC.".to_owned())?;
                (secret, false)
            }
        };

        let (host_peer, welcome) = {
            let mut state = data.lock().unwrap();
            match HostPeer::accept_with_pairing(
                &mut state.router,
                phone,
                &secret,
                &host_nonce,
                &phone_nonce,
                &first_packet,
                monotonic_ms(),
                newly_paired,
            ) {
                Ok(accepted) => accepted,
                Err(error) => {
                    if created_pair {
                        let _ = state.router.forget(phone);
                    }
                    return Err(format!("Phone authentication failed: {error:?}"));
                }
            }
        };
        let slot = host_peer.slot().index();
        let session = host_peer.session();
        let phone_key = encode_hex(&phone.0);

        if let Err(error) = bridge.connect_player(slot, &phone_key) {
            let _ = host_peer.disconnect(&mut data.lock().unwrap().router);
            if created_pair {
                let _ = data.lock().unwrap().router.forget(phone);
            }
            return Err(error);
        }

        if newly_paired {
            let device_secret = derive_device_secret(&secret, &phone.0)
                .map_err(|error| format!("Could not create the phone key: {error:?}"))?;
            data.lock().unwrap().secrets.insert(phone, device_secret);
        }
        if let Err(error) = persist_files(&data, &pairings_file, &secrets_file) {
            let _ = bridge.disconnect_player(slot);
            let _ = host_peer.disconnect(&mut data.lock().unwrap().router);
            return Err(error);
        }

        write_frame(&mut stream, &welcome).map_err(|error| error.to_string())?;
        if newly_paired {
            let mut state = data.lock().unwrap();
            if state
                .pending_pairing
                .as_ref()
                .is_some_and(|pair| pair.code == secret)
            {
                state.pending_pairing = None;
            }
        }

        let (rumble_tx, rumble_rx) = mpsc::channel();
        let (cancel_tx, cancel_rx) = mpsc::channel();
        {
            let mut state = data.lock().unwrap();
            state.live.insert(
                phone,
                LiveRoute {
                    session,
                    slot,
                    rumble: rumble_tx,
                    cancel: cancel_tx,
                },
            );
        }

        let mut reader_stream = stream.try_clone().map_err(|error| error.to_string())?;
        let writer_stream = Arc::new(Mutex::new(
            stream.try_clone().map_err(|error| error.to_string())?,
        ));
        let peer = Arc::new(Mutex::new(host_peer));
        let (done_tx, done_rx) = mpsc::channel();
        let reader_data = data.clone();
        let reader_bridge = bridge.clone();
        let reader_peer = peer.clone();
        let reader = thread::Builder::new()
            .name(format!("controlon-input-{slot}"))
            .spawn(move || {
                loop {
                    let packet = match read_frame(&mut reader_stream) {
                        Ok(packet) => packet,
                        Err(_) => break,
                    };
                    let result = {
                        let mut peer = reader_peer.lock().unwrap();
                        let mut state = reader_data.lock().unwrap();
                        peer.receive(&mut state.router, &packet, monotonic_ms())
                    };
                    match result {
                        Ok(PeerEvent::Input(input)) => {
                            reader_bridge.submit(input.slot.index(), input.state)
                        }
                        Ok(PeerEvent::Heartbeat) => {}
                        Err(_) => break,
                    }
                }
                let _ = done_tx.send(());
            })
            .map_err(|error| error.to_string())?;

        loop {
            match rumble_rx.recv_timeout(Duration::from_millis(20)) {
                Ok(rumble) => {
                    let packet = {
                        let mut session_peer = peer.lock().unwrap();
                        let mut state = data.lock().unwrap();
                        session_peer.send_rumble(&mut state.router, rumble).ok()
                    };
                    if let Some(packet) = packet {
                        let mut output = writer_stream.lock().unwrap();
                        if write_frame(&mut *output, &packet).is_err() {
                            break;
                        }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !matches!(done_rx.try_recv(), Err(TryRecvError::Empty))
                || !matches!(cancel_rx.try_recv(), Err(TryRecvError::Empty))
            {
                break;
            }
        }
        let _ = writer_stream
            .lock()
            .unwrap()
            .shutdown(std::net::Shutdown::Both);
        let _ = reader.join();

        let disconnected = {
            let mut state = data.lock().unwrap();
            let released = state.router.detach(phone, session);
            let current = state
                .live
                .get(&phone)
                .is_some_and(|route| route.session == session);
            if current {
                state.live.remove(&phone);
            }
            released.is_some() && current
        };
        if disconnected {
            bridge.disconnect_player(slot);
        }
        persist_files(&data, &pairings_file, &secrets_file)?;
        Ok(())
    })();

    if let Err(_error) = result {
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
}

fn run_watchdog(data: Arc<Mutex<HostData>>, bridge: Arc<BridgeClient>) {
    thread::Builder::new()
        .name("controlon-input-watchdog".into())
        .spawn(move || loop {
            thread::sleep(Duration::from_millis(100));
            let expired = {
                let mut state = data.lock().unwrap();
                state.router.expire(monotonic_ms(), INPUT_TIMEOUT)
            };
            for route in expired {
                let (cancel, current) = {
                    let mut state = data.lock().unwrap();
                    let current = state
                        .live
                        .get(&route.phone)
                        .is_some_and(|live| live.session == route.session);
                    let cancel = if current {
                        state.live.remove(&route.phone).map(|live| live.cancel)
                    } else {
                        None
                    };
                    (cancel, current)
                };
                if current {
                    if let Some(cancel) = cancel {
                        let _ = cancel.send(());
                    }
                    bridge.disconnect_player(route.slot.index());
                }
            }
        })
        .ok();
}

fn persist_files(
    data: &Arc<Mutex<HostData>>,
    pairings_file: &Path,
    secrets_file: &Path,
) -> Result<(), String> {
    let (pairings, secrets) = {
        let state = data.lock().unwrap();
        let snapshot = state
            .router
            .snapshot()
            .to_json()
            .map_err(|error| error.to_string())?;
        let secrets = StoredSecrets {
            format_version: 1,
            entries: state
                .secrets
                .iter()
                .map(|(phone, secret)| StoredSecret {
                    phone: *phone,
                    secret: *secret,
                })
                .collect(),
        };
        (
            snapshot,
            serde_json::to_vec(&secrets).map_err(|error| error.to_string())?,
        )
    };
    write_atomic(pairings_file, pairings.as_bytes())?;
    secret_store::write_protected(secrets_file, &secrets)
}

fn read_frame(stream: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut size = [0; 4];
    stream.read_exact(&mut size)?;
    let size = u32::from_be_bytes(size) as usize;
    if !(24..=16_408).contains(&size) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "frame length out of range",
        ));
    }
    let mut packet = vec![0; size];
    stream.read_exact(&mut packet)?;
    Ok(packet)
}

fn write_frame(stream: &mut impl Write, packet: &[u8]) -> io::Result<()> {
    let size = u32::try_from(packet.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame too large"))?;
    stream.write_all(&size.to_be_bytes())?;
    stream.write_all(packet)?;
    stream.flush()
}

fn local_ipv4() -> String {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|socket| {
            socket.connect("8.8.8.8:80")?;
            socket.local_addr()
        })
        .map(|address| address.ip().to_string())
        .unwrap_or_else(|_| "Find this PC's local IP".into())
}

fn monotonic_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis()
        .min(u64::MAX as u128) as u64
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        result.push(HEX[(byte >> 4) as usize] as char);
        result.push(HEX[(byte & 0x0f) as usize] as char);
    }
    result
}
