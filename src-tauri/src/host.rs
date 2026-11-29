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
    net::{IpAddr, Ipv4Addr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc, Condvar, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 39137;
const PAIRING_LIFETIME: Duration = Duration::from_secs(120);
const INPUT_TIMEOUT: Duration = Duration::from_millis(1200);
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
    pub addresses: Vec<String>,
    pub port: u16,
    pub driver: String,
    pub driver_ready: bool,
    pub elevated: bool,
    pub paired_count: usize,
    pub connected_count: usize,
    pub controllers: Vec<ControllerStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingInfo {
    pub code: String,
    pub address: String,
    pub addresses: Vec<String>,
    pub port: u16,
    pub pc_name: String,
    pub expires_in_seconds: u64,
    pub qr_width: usize,
    pub qr_modules: Vec<bool>,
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

struct StoragePaths {
    pairings_file: PathBuf,
    secrets_file: PathBuf,
}

struct HostData {
    router: ControllerRouter,
    secrets: HashMap<PhoneId, [u8; 32]>,
    pending_pairing: Option<PendingPairing>,
    live: HashMap<PhoneId, LiveRoute>,
    paths: StoragePaths,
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
    elevated: Option<bool>,
}

enum BridgeEvent {
    Rumble { slot: usize, low: u16, high: u16 },
}

#[derive(Default)]
struct BridgeState {
    ready: bool,
    initialized: bool,
    elevated: bool,
    starting: bool,
    error: Option<String>,
    connected: HashSet<usize>,
    generation: u64,
}

struct BridgeClient {
    exe_path: PathBuf,
    state: Arc<(Mutex<BridgeState>, Condvar)>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<Option<Child>>,
    events_tx: Sender<BridgeEvent>,
    launch_lock: Mutex<()>,
}

impl BridgeClient {
    fn new(path: PathBuf) -> (Arc<Self>, Receiver<BridgeEvent>) {
        let (events_tx, events_rx) = mpsc::channel();
        let state = Arc::new((Mutex::new(BridgeState::default()), Condvar::new()));
        let client = Arc::new(Self {
            exe_path: path,
            state,
            writer: Mutex::new(None),
            child: Mutex::new(None),
            events_tx,
            launch_lock: Mutex::new(()),
        });
        if is_process_elevated() {
            let _ = client.ensure_started(false);
        }
        (client, events_rx)
    }

    fn ensure_started(&self, _prompt_uac: bool) -> Result<(), String> {
        {
            let state = self.state.0.lock().unwrap();
            if state.ready && self.writer.lock().unwrap().is_some() {
                return Ok(());
            }
        }
        let _guard = self.launch_lock.lock().unwrap();
        {
            let state = self.state.0.lock().unwrap();
            if state.ready && self.writer.lock().unwrap().is_some() {
                return Ok(());
            }
        }
        if !self.exe_path.exists() {
            let message = format!(
                "Virtual gamepad helper is missing: {}",
                self.exe_path.display()
            );
            self.state.0.lock().unwrap().error = Some(message.clone());
            return Err(message);
        }

        self.start_direct()?;

        self.wait_ready(Duration::from_secs(25))
    }

    fn start_direct(&self) -> Result<(), String> {
        let mut command = Command::new(&self.exe_path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command.spawn().map_err(|error| {
            let msg = format!("HIDMaestro bridge could not start: {error}");
            self.state.0.lock().unwrap().error = Some(msg.clone());
            msg
        })?;
        let stdin = child.stdin.take().ok_or("Bridge stdin unavailable.")?;
        let stdout = child.stdout.take().ok_or("Bridge stdout unavailable.")?;
        {
            let mut state = self.state.0.lock().unwrap();
            state.ready = false;
            state.error = None;
            state.starting = true;
        }
        *self.writer.lock().unwrap() = Some(Box::new(stdin));
        *self.child.lock().unwrap() = Some(child);
        self.spawn_reader(stdout);
        Ok(())
    }

    fn start_elevated_loopback(&self) -> Result<(), String> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|error| format!("Could not open local bridge socket: {error}"))?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;

        let mut token_bytes = [0u8; 16];
        getrandom::fill(&mut token_bytes).map_err(|error| error.to_string())?;
        let token = encode_hex(&token_bytes);
        let args = format!("--bridge-port {port} --bridge-token {token}");

        {
            let mut state = self.state.0.lock().unwrap();
            state.ready = false;
            state.error = None;
            state.starting = true;
        }

        if let Err(error) = launch_elevated(&self.exe_path, &args) {
            let mut state = self.state.0.lock().unwrap();
            state.starting = false;
            state.error = Some(error.clone());
            return Err(error);
        }

        let deadline = Instant::now() + Duration::from_secs(20);
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        let msg = "Timed out waiting for elevated virtual-controller bridge.".to_owned();
                        let mut state = self.state.0.lock().unwrap();
                        state.starting = false;
                        state.error = Some(msg.clone());
                        return Err(msg);
                    }
                    thread::sleep(Duration::from_millis(25));
                }
                Err(error) => {
                    let msg = format!("Local bridge connection failed: {error}");
                    let mut state = self.state.0.lock().unwrap();
                    state.starting = false;
                    state.error = Some(msg.clone());
                    return Err(msg);
                }
            }
        };

        let _ = stream.set_nonblocking(false);
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let reader_stream = stream.try_clone().map_err(|error| error.to_string())?;
        let mut reader = BufReader::new(reader_stream);
        let mut auth_line = String::new();
        reader
            .read_line(&mut auth_line)
            .map_err(|error| format!("Bridge handshake failed: {error}"))?;
        if auth_line.trim() != token {
            return Err("Bridge authentication token mismatch.".into());
        }
        let _ = stream.set_read_timeout(None);

        *self.writer.lock().unwrap() = Some(Box::new(stream));
        self.spawn_reader_buf(reader);
        Ok(())
    }

    fn spawn_reader<R: Read + Send + 'static>(&self, stdout: R) {
        self.spawn_reader_buf(BufReader::new(stdout));
    }

    fn spawn_reader_buf<R: Read + Send + 'static>(&self, reader: BufReader<R>) {
        let gen = {
            let mut b = self.state.0.lock().unwrap();
            b.generation += 1;
            b.generation
        };
        let state = self.state.clone();
        let events_tx = self.events_tx.clone();
        thread::Builder::new()
            .name("controlon-hid-status".into())
            .spawn(move || {
                for line in reader.lines().map_while(Result::ok) {
                    let Ok(message) = serde_json::from_str::<BridgeResponse>(&line) else {
                        continue;
                    };
                    let (lock, changed) = &*state;
                    let mut bridge = lock.lock().unwrap();
                    match message.kind.as_str() {
                        "ready" => {
                            bridge.ready = true;
                            bridge.starting = false;
                            bridge.error = None;
                            if let Some(elevated) = message.elevated {
                                bridge.elevated = elevated;
                            }
                        }
                        "initialized" => {
                            bridge.initialized = true;
                            if let Some(elevated) = message.elevated {
                                bridge.elevated = elevated;
                            }
                        }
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
                if bridge.generation == gen {
                    bridge.ready = false;
                    bridge.starting = false;
                    bridge.connected.clear();
                    if bridge.error.is_none() {
                        bridge.error = Some("Virtual gamepad helper disconnected.".into());
                    }
                    changed.notify_all();
                }
            })
            .ok();
    }

    fn status(&self) -> (String, bool, bool) {
        let state = self.state.0.lock().unwrap();
        if let Some(error) = &state.error {
            return (error.clone(), false, state.elevated);
        }
        if state.starting {
            return ("Waiting for Windows driver permission…".into(), false, state.elevated);
        }
        if !state.ready {
            if is_process_elevated() {
                return ("Starting HID bridge…".into(), false, true);
            }
            return (
                "Ready · click Enable driver (or connect phone) to allow virtual pads".into(),
                false,
                false,
            );
        }
        if !state.connected.is_empty() {
            return ("HIDMaestro active".into(), true, state.elevated);
        }
        if state.initialized {
            ("HIDMaestro ready".into(), true, state.elevated)
        } else {
            ("HID bridge ready · starts on connect".into(), true, state.elevated)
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
        let mut writer_guard = self.writer.lock().unwrap();
        let output = writer_guard
            .as_mut()
            .ok_or_else(|| self.status().0)?;
        output
            .write_all(&bytes)
            .and_then(|_| output.write_all(b"\n"))
            .and_then(|_| output.flush())
            .map_err(|error| format!("Could not send a gamepad command: {error}"))
    }

    fn initialize_and_firewall(&self) -> Result<(), String> {
        self.ensure_started(false)?;
        {
            let mut state = self.state.0.lock().unwrap();
            state.error = None;
        }
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().into_owned());
        self.send(json!({"type": "init", "program": exe}))?;
        let (lock, changed) = &*self.state;
        let state = lock.lock().unwrap();
        let (state, _) = changed
            .wait_timeout_while(state, Duration::from_secs(30), |s| {
                !s.initialized && s.error.is_none()
            })
            .unwrap();
        if state.initialized {
            Ok(())
        } else {
            Err(state
                .error
                .clone()
                .unwrap_or_else(|| "Could not initialize virtual controller driver.".into()))
        }
    }

    fn connect_player(&self, slot: usize, phone_id: &str) -> Result<(), String> {
        self.ensure_started(false)?;
        {
            let mut state = self.state.0.lock().unwrap();
            state.error = None;
        }
        self.send(json!({"type":"connect", "slot":slot, "phoneId":phone_id}))?;
        let (lock, changed) = &*self.state;
        let state = lock.lock().unwrap();
        let (state, _) = changed
            .wait_timeout_while(state, Duration::from_secs(30), |s| {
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
        let is_connected = self.state.0.lock().unwrap().connected.contains(&slot);
        if is_connected {
            if let Err(err) = self.send(json!({
                "type":"input", "slot":slot, "buttons":gamepad.buttons,
                "leftX":gamepad.left_x, "leftY":gamepad.left_y,
                "rightX":gamepad.right_x, "rightY":gamepad.right_y,
                "leftTrigger":gamepad.left_trigger, "rightTrigger":gamepad.right_trigger
            })) {
                if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
                    let path = PathBuf::from(dir).join("ControlON").join("host_debug.log");
                    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                        let _ = writeln!(f, "submit send err: {err}");
                    }
                }
            }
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
        if let Some(mut output) = self.writer.lock().ok().and_then(|mut w| w.take()) {
            let _ = output.write_all(b"{\"type\":\"quit\"}\n");
            let _ = output.flush();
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
            paths: StoragePaths {
                pairings_file,
                secrets_file,
            },
        }));
        let (bridge, events) = BridgeClient::new(bridge_exe);
        dispatch_rumble_events(events, data.clone());

        let init_bridge = bridge.clone();
        thread::Builder::new()
            .name("controlon-driver-init".into())
            .spawn(move || {
                let _ = init_bridge.initialize_and_firewall();
            })
            .ok();

        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .map_err(|error| format!("ControlON could not listen on port {PORT}: {error}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|error| format!("Could not configure the local network listener: {error}"))?;
        run_listener(listener, data.clone(), bridge.clone());
        run_udp_discovery(data.clone());
        run_watchdog(data.clone(), bridge.clone());

        Ok(Self { data, bridge })
    }

    pub fn update_data_dir(&self, data_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(data_dir)
            .map_err(|error| format!("Could not open ControlON data folder: {error}"))?;
        {
            let mut state = self.data.lock().unwrap();
            state.paths = StoragePaths {
                pairings_file: data_dir.join("pairings.json"),
                secrets_file: data_dir.join("paired-phones.dpapi"),
            };
        }
        persist_files(&self.data)
    }

    pub fn enable_driver(&self) -> Result<(), String> {
        self.bridge.initialize_and_firewall()
    }

    pub fn status(&self) -> HostStatus {
        let addresses = local_ipv4s();
        let primary = addresses
            .first()
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".into());
        let (driver, driver_ready, elevated) = self.bridge.status();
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
            address: primary,
            addresses,
            port: PORT,
            driver,
            driver_ready,
            elevated,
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
        let code = encode_hex(&code);
        let addresses = local_ipv4s();
        let primary = addresses
            .first()
            .cloned()
            .unwrap_or_else(|| "127.0.0.1".into());
        let pc_name = host_display_name();
        let mut payload = format!(
            "controlon://pair?host={primary}&port={PORT}&code={code}&name={}",
            url_encode_component(&pc_name)
        );
        if addresses.len() > 1 {
            payload.push_str("&alt=");
            payload.push_str(&addresses[1..].join(","));
        }
        let qr = qrcode::QrCode::new(payload.as_bytes())
            .map_err(|error| format!("Could not create the pairing QR code: {error}"))?;
        Ok(PairingInfo {
            code,
            address: primary,
            addresses,
            port: PORT,
            pc_name,
            expires_in_seconds: PAIRING_LIFETIME.as_secs(),
            qr_width: qr.width(),
            qr_modules: qr
                .to_colors()
                .iter()
                .map(|color| *color == qrcode::Color::Dark)
                .collect(),
        })
    }

    pub fn disconnect_slot(&self, slot: usize) -> Result<(), String> {
        let slot_id = SlotId::new(slot).ok_or_else(|| "Invalid player slot.".to_owned())?;
        let cancel = {
            let mut state = self.data.lock().unwrap();
            let status = state.router.status(slot_id);
            let Some(phone) = status.phone else {
                return Ok(());
            };
            state.live.remove(&phone).map(|route| {
                let _ = state.router.detach(phone, route.session);
                route.cancel
            })
        };
        if let Some(cancel) = cancel {
            let _ = cancel.send(());
            self.bridge.disconnect_player(slot);
            persist_files(&self.data)?;
        }
        Ok(())
    }

    pub fn forget_phone(&self, slot: usize) -> Result<(), String> {
        let slot_id = SlotId::new(slot).ok_or_else(|| "Invalid player slot.".to_owned())?;
        let _ = self.disconnect_slot(slot);
        {
            let mut state = self.data.lock().unwrap();
            let Some(phone) = state.router.status(slot_id).phone else {
                return Ok(());
            };
            state
                .router
                .forget(phone)
                .map_err(|error| format!("Could not forget controller: {error:?}"))?;
            state.secrets.remove(&phone);
        }
        persist_files(&self.data)
    }

    pub fn test_rumble(&self, slot: usize) -> Result<(), String> {
        let route_tx = {
            let state = self.data.lock().unwrap();
            let route = state
                .live
                .values()
                .find(|route| route.slot == slot)
                .ok_or_else(|| format!("Player {} is not connected.", slot + 1))?;
            route.rumble.clone()
        };
        // Log test_rumble for diagnostics
        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
            let path = std::path::PathBuf::from(dir).join("ControlON").join("host_debug.log");
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                let _ = writeln!(f, "test_rumble slot={slot} → sending");
            }
        }
        route_tx
            .send(Rumble {
                low_frequency: 45_000,
                high_frequency: 36_000,
            })
            .map_err(|_| "Could not reach connected phone.".to_owned())?;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(220));
            let _ = route_tx.send(Rumble {
                low_frequency: 0,
                high_frequency: 0,
            });
        });
        Ok(())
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

fn run_udp_discovery(data: Arc<Mutex<HostData>>) {
    thread::Builder::new()
        .name("controlon-udp-discovery".into())
        .spawn(move || {
            let Ok(socket) = UdpSocket::bind(("0.0.0.0", PORT)) else {
                return;
            };
            let _ = socket.set_broadcast(true);
            let mut buf = [0u8; 256];
            loop {
                let Ok((len, from)) = socket.recv_from(&mut buf) else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                let Ok(text) = std::str::from_utf8(&buf[..len]) else {
                    continue;
                };
                if !text.starts_with("CON1_DISCOVER") {
                    continue;
                }
                let phone_hex = text.strip_prefix("CON1_DISCOVER:").unwrap_or("").trim();
                let (paired, connected_count) = {
                    let state = data.lock().unwrap();
                    let paired = decode_hex_16(phone_hex)
                        .map(|bytes| state.secrets.contains_key(&PhoneId(bytes)))
                        .unwrap_or(false);
                    (paired, state.router.connected_count())
                };
                let addresses = local_ipv4s();
                let primary = addresses
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "127.0.0.1".into());
                let reply = json!({
                    "magic": "CON1",
                    "name": host_display_name(),
                    "address": primary,
                    "addresses": addresses,
                    "port": PORT,
                    "paired": paired,
                    "connectedCount": connected_count,
                });
                if let Ok(payload) = serde_json::to_vec(&reply) {
                    let _ = socket.send_to(&payload, from);
                }
            }
        })
        .ok();
}

fn run_listener(listener: TcpListener, data: Arc<Mutex<HostData>>, bridge: Arc<BridgeClient>) {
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
                        let attempts = attempts.clone();
                        thread::Builder::new()
                            .name("controlon-phone-peer".into())
                            .spawn(move || {
                                handle_connection(stream, data, bridge);
                                attempts.fetch_sub(1, Ordering::Relaxed);
                            })
                            .ok();
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(20))
                    }
                    Err(_) => thread::sleep(Duration::from_millis(250)),
                }
            }
        })
        .ok();
}

fn send_plaintext_error(stream: &mut TcpStream, message: &str) {
    let bytes = message.as_bytes();
    let len = bytes.len().min(512);
    let _ = stream.write_all(b"ERR1");
    let _ = stream.write_all(&(len as u16).to_be_bytes());
    let _ = stream.write_all(&bytes[..len]);
    let _ = stream.flush();
}

fn handle_connection(mut stream: TcpStream, data: Arc<Mutex<HostData>>, bridge: Arc<BridgeClient>) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(35)));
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
                        "Pairing code expired. Tap Pair phone on the PC for a fresh QR code."
                            .to_owned()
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
                let secret = *state.secrets.get(&phone).ok_or_else(|| {
                    "This phone is not paired with this PC yet. Scan the QR code on your PC."
                        .to_owned()
                })?;
                (secret, false)
            }
        };

        // If the phone already had a live session (e.g. abrupt drop), replace it cleanly.
        let stale_cancel = {
            let mut state = data.lock().unwrap();
            if let Some(existing) = state.live.remove(&phone) {
                let _ = state.router.detach(phone, existing.session);
                Some((existing.slot, existing.cancel))
            } else {
                None
            }
        };
        if let Some((old_slot, cancel)) = stale_cancel {
            let _ = cancel.send(());
            bridge.disconnect_player(old_slot);
            thread::sleep(Duration::from_millis(60));
        }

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
                Ok((mut accepted, mut welcome_pkt)) => {
                    let existing_slot = accepted.slot();
                    if let Some(raw_name) = state.router.status(existing_slot).display_name {
                        if let Some((clean_name, preferred_slot)) = parse_slot_preference(&raw_name) {
                            let _ = state.router.rename(phone, clean_name);
                            if preferred_slot != existing_slot {
                                if let Some(detached) = state.router.detach(phone, accepted.session()) {
                                    let _ = detached;
                                    if state.router.reassign(phone, preferred_slot).is_ok() {
                                        if let Ok((reaccepted, rewelcome)) = HostPeer::accept_with_pairing(
                                            &mut state.router,
                                            phone,
                                            &secret,
                                            &host_nonce,
                                            &phone_nonce,
                                            &first_packet,
                                            monotonic_ms(),
                                            newly_paired,
                                        ) {
                                            let _ = state.router.rename(phone, parse_slot_preference(&raw_name).map(|x| x.0).unwrap_or(raw_name));
                                            accepted = reaccepted;
                                            welcome_pkt = rewelcome;
                                        }
                                    } else {
                                        let _ = state.router.connect(phone, monotonic_ms());
                                    }
                                }
                            }
                        }
                    }
                    (accepted, welcome_pkt)
                }
                Err(error) => {
                    if created_pair {
                        let _ = state.router.forget(phone);
                    }
                    return Err(if newly_paired {
                        "Invalid or expired pairing code. Scan the latest QR code on the PC."
                            .into()
                    } else {
                        format!("Phone authentication failed ({error:?}). Scan a fresh QR code to re-pair.")
                    });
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
        if let Err(error) = persist_files(&data) {
            bridge.disconnect_player(slot);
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
        let _ = reader_stream.set_read_timeout(None);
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
                while let Ok(packet) = read_frame(&mut reader_stream) {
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
                        let result = write_frame(&mut *output, &packet);
                        // Log rumble send result for diagnostics
                        if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
                            let path = std::path::PathBuf::from(dir).join("ControlON").join("host_debug.log");
                            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                                match &result {
                                    Ok(_) => { let _ = writeln!(f, "rumble sent low={} high={} bytes={}", rumble.low_frequency, rumble.high_frequency, packet.len()); }
                                    Err(e) => { let _ = writeln!(f, "rumble send err: {e}"); }
                                }
                            }
                        }
                        if result.is_err() {
                            break;
                        }
                    } else if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
                        let path = std::path::PathBuf::from(dir).join("ControlON").join("host_debug.log");
                        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
                            let _ = writeln!(f, "rumble route stale (send_rumble returned None) low={} high={}", rumble.low_frequency, rumble.high_frequency);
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
        persist_files(&data)?;
        Ok(())
    })();

    if let Err(error) = result {
        send_plaintext_error(&mut stream, &error);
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

fn persist_files(data: &Arc<Mutex<HostData>>) -> Result<(), String> {
    let (pairings, secrets, pairings_file, secrets_file) = {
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
            state.paths.pairings_file.clone(),
            state.paths.secrets_file.clone(),
        )
    };
    write_atomic(&pairings_file, pairings.as_bytes())?;
    secret_store::write_protected(&secrets_file, &secrets)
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

fn local_ipv4s() -> Vec<String> {
    let mut ips: Vec<Ipv4Addr> = Vec::new();
    for probe in ["8.8.8.8:80", "192.168.1.1:80", "10.0.0.1:80"] {
        if let Ok(socket) = UdpSocket::bind("0.0.0.0:0") {
            if socket.connect(probe).is_ok() {
                if let Ok(addr) = socket.local_addr() {
                    if let IpAddr::V4(v4) = addr.ip() {
                        if is_lan_candidate(v4) && !ips.contains(&v4) {
                            ips.push(v4);
                        }
                    }
                }
            }
        }
    }
    let hostname = host_display_name();
    if let Ok(addrs) = (hostname.as_str(), PORT).to_socket_addrs() {
        for addr in addrs {
            if let IpAddr::V4(v4) = addr.ip() {
                if is_lan_candidate(v4) && !ips.contains(&v4) {
                    ips.push(v4);
                }
            }
        }
    }
    ips.sort_by_key(|ip| {
        let o = ip.octets();
        // Prefer standard home/Wi-Fi 192.168.x.x / 10.x.x.x over virtual adapters
        if o[0] == 192 && o[1] == 168 {
            0u8
        } else if o[0] == 10 {
            1
        } else if o[0] == 172 && (16..=31).contains(&o[1]) {
            2
        } else {
            3
        }
    });
    ips.into_iter().map(|ip| ip.to_string()).collect()
}

fn is_lan_candidate(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() && !ip.is_multicast()
}

fn parse_slot_preference(raw_name: &str) -> Option<(String, SlotId)> {
    for idx in 0..controlon_core::MAX_CONTROLLERS {
        let tag = format!("@P{}", idx + 1);
        if let Some(clean) = raw_name.strip_suffix(&tag) {
            let trimmed = clean.trim();
            let final_name = if trimmed.is_empty() {
                "Android phone".to_owned()
            } else {
                trimmed.to_owned()
            };
            if let Some(slot) = SlotId::new(idx) {
                return Some((final_name, slot));
            }
        }
    }
    None
}

fn host_display_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "ControlON-PC".into())
}

fn url_encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(char::from_digit((b >> 4) as u32, 16).unwrap());
            out.push(char::from_digit((b & 0xf) as u32, 16).unwrap());
        }
    }
    out
}

fn decode_hex_16(hex: &str) -> Option<[u8; 16]> {
    if hex.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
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

#[cfg(windows)]
fn is_process_elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut returned = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut returned,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
fn is_process_elevated() -> bool {
    true
}

#[cfg(windows)]
fn launch_elevated(exe: &Path, args: &str) -> Result<(), String> {
    use std::{iter, os::windows::ffi::OsStrExt};
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_HIDE};

    let verb: Vec<u16> = "runas".encode_utf16().chain(iter::once(0)).collect();
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain(iter::once(0)).collect();
    let params: Vec<u16> = args.encode_utf16().chain(iter::once(0)).collect();
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            params.as_ptr(),
            std::ptr::null(),
            SW_HIDE,
        )
    };
    if (result as isize) <= 32 {
        return Err("Windows administrator permission was cancelled or denied.".into());
    }
    Ok(())
}

#[cfg(not(windows))]
fn launch_elevated(_exe: &Path, _args: &str) -> Result<(), String> {
    Err("Elevation is only supported on Windows.".into())
}

// Keep unused AtomicBool warning away when compiled cleanly
#[allow(dead_code)]
fn _unused_atomic(_: &AtomicBool) {}
