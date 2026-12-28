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
        mpsc::{self, Receiver, Sender},
        Arc, Condvar, Mutex, OnceLock,
    },
    thread,
    time::{Duration, Instant},
};

const PORT: u16 = 39137;
const PAIRING_LIFETIME: Duration = Duration::from_secs(120);
const INPUT_TIMEOUT: Duration = Duration::from_secs(5);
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
    pub pairing_completed: bool,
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
    pub qr_logo: bool,
    pub qr_modules: Vec<bool>,
}

struct PendingPairing {
    code: [u8; 32],
    expires_at: Instant,
}

struct LiveRoute {
    session: controlon_core::SessionId,
    slot: usize,
    writer: Sender<WriterMsg>,
    rumble: Rumble,
    last_rumble_sent: Instant,
}

enum WriterMsg {
    Rumble(Rumble),
    Shutdown,
}

struct StoragePaths {
    pairings_file: PathBuf,
    secrets_file: PathBuf,
}

struct HostData {
    router: ControllerRouter,
    secrets: HashMap<PhoneId, [u8; 32]>,
    pending_pairing: Option<PendingPairing>,
    pairing_completed: bool,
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
    verified_once: bool,
    intentional_stop: bool,
    elevated: bool,
    starting: bool,
    error: Option<String>,
    connected: HashSet<usize>,
    generation: u64,
}

struct BridgeWriter {
    sink: Box<dyn Write + Send>,
    buf: Vec<u8>,
}

struct BridgeClient {
    exe_path: PathBuf,
    state: Arc<(Mutex<BridgeState>, Condvar)>,
    writer: Mutex<Option<BridgeWriter>>,
    child: Mutex<Option<Child>>,
    connected_mask: Arc<AtomicUsize>,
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
            connected_mask: Arc::new(AtomicUsize::new(0)),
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
            let msg = format!("Virtual gamepad bridge could not start: {error}");
            self.state.0.lock().unwrap().error = Some(msg.clone());
            msg
        })?;
        let stdin = child.stdin.take().ok_or("Bridge stdin unavailable.")?;
        let stdout = child.stdout.take().ok_or("Bridge stdout unavailable.")?;
        {
            let mut state = self.state.0.lock().unwrap();
            state.ready = false;
            state.initialized = false;
            state.intentional_stop = false;
            state.error = None;
            state.starting = true;
            state.connected.clear();
        }
        self.connected_mask.store(0, Ordering::Release);
        *self.writer.lock().unwrap() = Some(BridgeWriter {
            sink: Box::new(stdin),
            buf: Vec::with_capacity(256),
        });
        *self.child.lock().unwrap() = Some(child);
        self.spawn_reader(stdout);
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
        let connected_mask = self.connected_mask.clone();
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
                            bridge.verified_once = true;
                            if let Some(elevated) = message.elevated {
                                bridge.elevated = elevated;
                            }
                        }
                        "connected" => {
                            if let Some(slot) = message.slot {
                                bridge.connected.insert(slot);
                                if slot < usize::BITS as usize {
                                    connected_mask.fetch_or(1 << slot, Ordering::Release);
                                }
                            }
                        }
                        "disconnected" => {
                            if let Some(slot) = message.slot {
                                bridge.connected.remove(&slot);
                                if slot < usize::BITS as usize {
                                    connected_mask.fetch_and(!(1 << slot), Ordering::Release);
                                }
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
                    let intentional = bridge.intentional_stop;
                    bridge.ready = false;
                    bridge.initialized = false;
                    bridge.starting = false;
                    bridge.connected.clear();
                    connected_mask.store(0, Ordering::Release);
                    if !intentional && bridge.error.is_none() {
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
            return (
                "Waiting for Windows driver permission…".into(),
                false,
                state.elevated,
            );
        }
        if !state.connected.is_empty() {
            return ("ViGEmBus active".into(), true, state.elevated);
        }
        if state.initialized || state.verified_once {
            return ("ViGEmBus ready".into(), true, state.elevated);
        }
        if !state.ready {
            if is_process_elevated() {
                return ("Starting ViGEm host…".into(), false, true);
            }
            return (
                "Ready · click Enable driver (or connect phone) to allow virtual pads".into(),
                false,
                false,
            );
        }
        (
            "Virtual gamepad bridge ready · starts on connect".into(),
            true,
            state.elevated,
        )
    }

    fn is_running(&self) -> bool {
        self.child.lock().unwrap().is_some()
    }

    fn stop_if_idle(&self) {
        let _guard = self.launch_lock.lock().unwrap();
        {
            let mut state = self.state.0.lock().unwrap();
            if !state.connected.is_empty() || state.starting {
                return;
            }
            state.intentional_stop = true;
            state.ready = false;
            state.initialized = false;
        }
        self.connected_mask.store(0, Ordering::Release);
        if let Some(mut writer) = self.writer.lock().unwrap().take() {
            let _ = writer.sink.write_all(b"{\"type\":\"quit\"}\n");
            let _ = writer.sink.flush();
        }
        if let Some(mut child) = self.child.lock().unwrap().take() {
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn shutdown(&self) {
        let _guard = self.launch_lock.lock().unwrap();
        {
            let mut state = self.state.0.lock().unwrap();
            state.intentional_stop = true;
            state.ready = false;
            state.initialized = false;
            state.connected.clear();
        }
        self.connected_mask.store(0, Ordering::Release);
        if let Some(mut writer) = self.writer.lock().unwrap().take() {
            let _ = writer.sink.write_all(b"{\"type\":\"quit\"}\n");
            let _ = writer.sink.flush();
        }
        if let Some(mut child) = self.child.lock().unwrap().take() {
            for _ in 0..20 {
                if matches!(child.try_wait(), Ok(Some(_))) {
                    return;
                }
                thread::sleep(Duration::from_millis(25));
            }
            let _ = child.kill();
            let _ = child.wait();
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
                .unwrap_or_else(|| "Virtual gamepad driver is not ready yet.".into()))
        }
    }

    fn send(&self, command: serde_json::Value) -> Result<(), String> {
        let bytes = serde_json::to_vec(&command).map_err(|error| error.to_string())?;
        let mut writer_guard = self.writer.lock().unwrap();
        let output = writer_guard.as_mut().ok_or_else(|| self.status().0)?;
        output
            .sink
            .write_all(&bytes)
            .and_then(|_| output.sink.write_all(b"\n"))
            .and_then(|_| output.sink.flush())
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
        if slot >= usize::BITS as usize {
            return;
        }
        if (self.connected_mask.load(Ordering::Acquire) & (1 << slot)) == 0 {
            return;
        }
        let mut writer_guard = self.writer.lock().unwrap();
        let Some(output) = writer_guard.as_mut() else {
            return;
        };
        if write_input_json(&mut output.buf, slot, gamepad).is_ok() {
            let _ = output.sink.write_all(&output.buf);
            let _ = output.sink.flush();
        }
    }

    fn disconnect_player(&self, slot: usize) {
        if slot < usize::BITS as usize
            && (self.connected_mask.load(Ordering::Acquire) & (1 << slot)) != 0
        {
            let _ = self.send(json!({"type":"disconnect", "slot":slot}));
        }
    }
}

impl Drop for BridgeClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct HostService {
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    activity: Arc<(Mutex<u64>, Condvar)>,
    shutting_down: Arc<AtomicBool>,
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
            pairing_completed: false,
            live: HashMap::new(),
            paths: StoragePaths {
                pairings_file,
                secrets_file,
            },
        }));
        let (bridge, events) = BridgeClient::new(bridge_exe);
        let activity = Arc::new((Mutex::new(0u64), Condvar::new()));
        let shutting_down = Arc::new(AtomicBool::new(false));
        dispatch_rumble_events(events, data.clone());

        let init_bridge = bridge.clone();
        let init_activity = activity.clone();
        thread::Builder::new()
            .name("controlon-driver-init".into())
            .spawn(move || {
                let _ = init_bridge.initialize_and_firewall();
                notify_activity(&init_activity);
            })
            .ok();

        let listener = TcpListener::bind(("0.0.0.0", PORT))
            .map_err(|error| format!("ControlON could not listen on port {PORT}: {error}"))?;
        run_listener(
            listener,
            data.clone(),
            bridge.clone(),
            activity.clone(),
            shutting_down.clone(),
        );
        run_udp_discovery(data.clone(), shutting_down.clone());
        run_watchdog(
            data.clone(),
            bridge.clone(),
            activity.clone(),
            shutting_down.clone(),
        );

        Ok(Self {
            data,
            bridge,
            activity,
            shutting_down,
        })
    }

    pub fn connected_count(&self) -> usize {
        self.data.lock().unwrap().router.connected_count()
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::Release);
        notify_activity(&self.activity);
        let routes: Vec<(usize, Sender<WriterMsg>)> = {
            let mut state = self.data.lock().unwrap();
            let drained: Vec<_> = state.live.drain().collect();
            for (phone, route) in &drained {
                let _ = state.router.detach(*phone, route.session);
            }
            drained
                .into_iter()
                .map(|(_, route)| (route.slot, route.writer))
                .collect()
        };
        for (slot, writer) in routes {
            let _ = writer.send(WriterMsg::Shutdown);
            self.bridge.disconnect_player(slot);
        }
        let _ = persist_files(&self.data);
        self.bridge.shutdown();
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
            pairing_completed: state.pairing_completed,
            controllers,
        }
    }

    pub fn start_pairing(&self) -> Result<PairingInfo, String> {
        let mut code = [0u8; 32];
        getrandom::fill(&mut code)
            .map_err(|error| format!("Could not generate a secure pairing code: {error}"))?;
        let pairing_secret = code;
        let code = encode_hex(&code);
        let addresses = refresh_local_ipv4s();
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
        // High error correction and an alignment-pattern-free center allow a small brand mark.
        let mut qr =
            qrcode::QrCode::with_error_correction_level(payload.as_bytes(), qrcode::EcLevel::H)
                .map_err(|error| format!("Could not create the pairing QR code: {error}"))?;
        let version = match qr.version() {
            qrcode::Version::Normal(version) => version,
            _ => 0,
        };
        let branded_version = match version {
            7..=13 => 14,
            21..=27 => 28,
            _ => version,
        };
        if branded_version != version {
            qr = qrcode::QrCode::with_version(
                payload.as_bytes(),
                qrcode::Version::Normal(branded_version),
                qrcode::EcLevel::H,
            )
            .map_err(|error| format!("Could not create the pairing QR code: {error}"))?;
        }
        let qr_logo = matches!(branded_version, 14..=20 | 28..=34);
        {
            let mut state = self.data.lock().unwrap();
            state.pairing_completed = false;
            state.pending_pairing = Some(PendingPairing {
                code: pairing_secret,
                expires_at: Instant::now() + PAIRING_LIFETIME,
            });
        }
        Ok(PairingInfo {
            code,
            address: primary,
            addresses,
            port: PORT,
            pc_name,
            expires_in_seconds: PAIRING_LIFETIME.as_secs(),
            qr_width: qr.width(),
            qr_logo,
            qr_modules: qr
                .to_colors()
                .iter()
                .map(|color| *color == qrcode::Color::Dark)
                .collect(),
        })
    }

    pub fn cancel_pairing(&self, code: &str) {
        let mut state = self.data.lock().unwrap();
        if state
            .pending_pairing
            .as_ref()
            .is_some_and(|pair| encode_hex(&pair.code) == code)
        {
            state.pending_pairing = None;
        }
    }

    pub fn disconnect_slot(&self, slot: usize) -> Result<(), String> {
        let slot_id = SlotId::new(slot).ok_or_else(|| "Invalid player slot.".to_owned())?;
        let writer = {
            let mut state = self.data.lock().unwrap();
            let status = state.router.status(slot_id);
            let Some(phone) = status.phone else {
                return Ok(());
            };
            state.live.remove(&phone).map(|route| {
                let _ = state.router.detach(phone, route.session);
                route.writer
            })
        };
        if let Some(writer) = writer {
            let _ = writer.send(WriterMsg::Shutdown);
            self.bridge.disconnect_player(slot);
            notify_activity(&self.activity);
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
            route.writer.clone()
        };
        route_tx
            .send(WriterMsg::Rumble(Rumble {
                low_frequency: 45_000,
                high_frequency: 36_000,
            }))
            .map_err(|_| "Could not reach connected phone.".to_owned())?;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(220));
            let _ = route_tx.send(WriterMsg::Rumble(Rumble {
                low_frequency: 0,
                high_frequency: 0,
            }));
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

fn notify_activity(activity: &Arc<(Mutex<u64>, Condvar)>) {
    let (lock, cv) = &**activity;
    let mut seq = lock.lock().unwrap();
    *seq = seq.wrapping_add(1);
    cv.notify_all();
}

fn dispatch_rumble_events(events: Receiver<BridgeEvent>, data: Arc<Mutex<HostData>>) {
    thread::Builder::new()
        .name("controlon-rumble-route".into())
        .spawn(move || {
            while let Ok(BridgeEvent::Rumble { slot, low, high }) = events.recv() {
                let mut state = data.lock().unwrap();
                if let Some(route) = state.live.values_mut().find(|route| route.slot == slot) {
                    route.rumble = Rumble {
                        low_frequency: low,
                        high_frequency: high,
                    };
                    route.last_rumble_sent = Instant::now();
                    let _ = route.writer.send(WriterMsg::Rumble(route.rumble));
                }
            }
        })
        .ok();
}

fn run_udp_discovery(data: Arc<Mutex<HostData>>, shutting_down: Arc<AtomicBool>) {
    thread::Builder::new()
        .name("controlon-udp-discovery".into())
        .spawn(move || {
            let Ok(socket) = UdpSocket::bind(("0.0.0.0", PORT)) else {
                return;
            };
            let _ = socket.set_broadcast(true);
            let mut buf = [0u8; 256];
            loop {
                if shutting_down.load(Ordering::Acquire) {
                    break;
                }
                let Ok((len, from)) = socket.recv_from(&mut buf) else {
                    if shutting_down.load(Ordering::Acquire) {
                        break;
                    }
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if shutting_down.load(Ordering::Acquire) {
                    break;
                }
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

fn run_listener(
    listener: TcpListener,
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    activity: Arc<(Mutex<u64>, Condvar)>,
    shutting_down: Arc<AtomicBool>,
) {
    thread::Builder::new()
        .name("controlon-lan-listener".into())
        .spawn(move || {
            let attempts = Arc::new(AtomicUsize::new(0));
            loop {
                if shutting_down.load(Ordering::Acquire) {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _)) => {
                        if shutting_down.load(Ordering::Acquire) {
                            drop(stream);
                            break;
                        }
                        if attempts.fetch_add(1, Ordering::Relaxed) >= MAX_CONNECTION_ATTEMPTS {
                            attempts.fetch_sub(1, Ordering::Relaxed);
                            drop(stream);
                            continue;
                        }
                        let data = data.clone();
                        let bridge = bridge.clone();
                        let activity = activity.clone();
                        let attempts = attempts.clone();
                        thread::Builder::new()
                            .name("controlon-phone-peer".into())
                            .spawn(move || {
                                handle_connection(stream, data, bridge, activity);
                                attempts.fetch_sub(1, Ordering::Relaxed);
                            })
                            .ok();
                    }
                    Err(_) => {
                        if shutting_down.load(Ordering::Acquire) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(250));
                    }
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

fn handle_connection(
    mut stream: TcpStream,
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    activity: Arc<(Mutex<u64>, Condvar)>,
) {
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
        let stale_writer = {
            let mut state = data.lock().unwrap();
            if let Some(existing) = state.live.remove(&phone) {
                let _ = state.router.detach(phone, existing.session);
                Some((existing.slot, existing.writer))
            } else {
                None
            }
        };
        if let Some((old_slot, writer)) = stale_writer {
            let _ = writer.send(WriterMsg::Shutdown);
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
                        if let Some((clean_name, preferred_slot)) = parse_slot_preference(&raw_name)
                        {
                            let _ = state.router.rename(phone, clean_name);
                            if preferred_slot != existing_slot
                                && !state.router.status(preferred_slot).connected
                            {
                                if state.router.detach(phone, accepted.session()).is_some() {
                                    if state.router.reassign(phone, preferred_slot).is_ok() {
                                        if let Ok((reaccepted, rewelcome)) =
                                            HostPeer::accept_with_pairing(
                                                &mut state.router,
                                                phone,
                                                &secret,
                                                &host_nonce,
                                                &phone_nonce,
                                                &first_packet,
                                                monotonic_ms(),
                                                newly_paired,
                                            )
                                        {
                                            let _ = state.router.rename(
                                                phone,
                                                parse_slot_preference(&raw_name)
                                                    .map(|x| x.0)
                                                    .unwrap_or(raw_name),
                                            );
                                            accepted = reaccepted;
                                            welcome_pkt = rewelcome;
                                        } else {
                                            return Err(
                                                "Phone authentication failed while assigning the preferred player slot."
                                                    .into(),
                                            );
                                        }
                                    } else {
                                        let (reaccepted, rewelcome) = HostPeer::accept_with_pairing(
                                            &mut state.router,
                                            phone,
                                            &secret,
                                            &host_nonce,
                                            &phone_nonce,
                                            &first_packet,
                                            monotonic_ms(),
                                            newly_paired,
                                        )
                                        .map_err(|error| {
                                            format!(
                                                "Phone authentication failed ({error:?}). Scan a fresh QR code to re-pair."
                                            )
                                        })?;
                                        accepted = reaccepted;
                                        welcome_pkt = rewelcome;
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
                        "Invalid or expired pairing code. Scan the latest QR code on the PC.".into()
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
                state.pairing_completed = true;
            }
        }

        let (writer_tx, writer_rx) = mpsc::channel();
        {
            let mut state = data.lock().unwrap();
            state.live.insert(
                phone,
                LiveRoute {
                    session,
                    slot,
                    writer: writer_tx.clone(),
                    rumble: Rumble::default(),
                    last_rumble_sent: Instant::now(),
                },
            );
        }
        notify_activity(&activity);

        let mut reader_stream = stream.try_clone().map_err(|error| error.to_string())?;
        let _ = reader_stream.set_read_timeout(None);
        let writer_stream = Arc::new(Mutex::new(
            stream.try_clone().map_err(|error| error.to_string())?,
        ));
        let peer = Arc::new(Mutex::new(host_peer));
        let reader_data = data.clone();
        let reader_bridge = bridge.clone();
        let reader_peer = peer.clone();
        let reader_done = writer_tx.clone();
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
                let _ = reader_done.send(WriterMsg::Shutdown);
            })
            .map_err(|error| error.to_string())?;

        while let Ok(msg) = writer_rx.recv() {
            match msg {
                WriterMsg::Rumble(rumble) => {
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
                WriterMsg::Shutdown => break,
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
        notify_activity(&activity);
        persist_files(&data)?;
        Ok(())
    })();

    if let Err(error) = result {
        send_plaintext_error(&mut stream, &error);
        let _ = stream.shutdown(std::net::Shutdown::Both);
    }
}

fn run_watchdog(
    data: Arc<Mutex<HostData>>,
    bridge: Arc<BridgeClient>,
    activity: Arc<(Mutex<u64>, Condvar)>,
    shutting_down: Arc<AtomicBool>,
) {
    const BRIDGE_IDLE_GRACE: Duration = Duration::from_secs(12);
    thread::Builder::new()
        .name("controlon-input-watchdog".into())
        .spawn(move || {
            let mut idle_since: Option<Instant> = None;
            loop {
                if shutting_down.load(Ordering::Acquire) {
                    break;
                }
                let expired = {
                    let mut state = data.lock().unwrap();
                    state.router.expire(monotonic_ms(), INPUT_TIMEOUT)
                };
                for route in expired {
                    let (writer, current) = {
                        let mut state = data.lock().unwrap();
                        let current = state
                            .live
                            .get(&route.phone)
                            .is_some_and(|live| live.session == route.session);
                        let writer = if current {
                            state.live.remove(&route.phone).map(|live| live.writer)
                        } else {
                            None
                        };
                        (writer, current)
                    };
                    if current {
                        if let Some(writer) = writer {
                            let _ = writer.send(WriterMsg::Shutdown);
                        }
                        bridge.disconnect_player(route.slot.index());
                    }
                }

                // XInput can report a motor state once and hold it indefinitely.
                // Refresh active effects so the mobile watchdog can distinguish that
                // from a stalled link. A lost bridge must release the motors.
                {
                    let mut state = data.lock().unwrap();
                    let mask = bridge.connected_mask.load(Ordering::Acquire);
                    for route in state.live.values_mut() {
                        if route.rumble == Rumble::default() {
                            continue;
                        }
                        if mask & (1 << route.slot) == 0 {
                            route.rumble = Rumble::default();
                        } else if route.last_rumble_sent.elapsed() < Duration::from_millis(250) {
                            continue;
                        }
                        route.last_rumble_sent = Instant::now();
                        let _ = route.writer.send(WriterMsg::Rumble(route.rumble));
                    }
                }

                let has_live = !data.lock().unwrap().live.is_empty();
                let (lock, cv) = &*activity;
                let seq_guard = lock.lock().unwrap();
                let seen_seq = *seq_guard;
                if has_live {
                    idle_since = None;
                    let _ = cv
                        .wait_timeout_while(seq_guard, Duration::from_millis(250), |seq| {
                            *seq == seen_seq && !shutting_down.load(Ordering::Acquire)
                        })
                        .unwrap();
                } else if bridge.is_running() {
                    drop(seq_guard);
                    let start = *idle_since.get_or_insert_with(Instant::now);
                    let elapsed = start.elapsed();
                    if elapsed >= BRIDGE_IDLE_GRACE {
                        bridge.stop_if_idle();
                        idle_since = None;
                    } else {
                        let remaining = BRIDGE_IDLE_GRACE - elapsed;
                        let seq_guard = lock.lock().unwrap();
                        let seen_seq = *seq_guard;
                        let _ = cv
                            .wait_timeout_while(seq_guard, remaining, |seq| {
                                *seq == seen_seq && !shutting_down.load(Ordering::Acquire)
                            })
                            .unwrap();
                    }
                } else {
                    idle_since = None;
                    drop(
                        cv.wait_while(seq_guard, |seq| {
                            *seq == seen_seq && !shutting_down.load(Ordering::Acquire)
                        })
                        .unwrap(),
                    );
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

type IpCache = Mutex<Option<(Instant, Vec<String>)>>;

fn ip_cache() -> &'static IpCache {
    static CACHE: OnceLock<IpCache> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn local_ipv4s() -> Vec<String> {
    const CACHE_TTL: Duration = Duration::from_secs(10);
    let cell = ip_cache();
    {
        let guard = cell.lock().unwrap();
        if let Some((at, ref cached)) = *guard {
            if at.elapsed() < CACHE_TTL {
                return cached.clone();
            }
        }
    }
    refresh_local_ipv4s()
}

fn refresh_local_ipv4s() -> Vec<String> {
    let fresh = compute_local_ipv4s();
    *ip_cache().lock().unwrap() = Some((Instant::now(), fresh.clone()));
    fresh
}

fn compute_local_ipv4s() -> Vec<String> {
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

fn write_input_json(buf: &mut Vec<u8>, slot: usize, gamepad: GamepadState) -> io::Result<()> {
    buf.clear();
    writeln!(
        buf,
        "{{\"type\":\"input\",\"slot\":{slot},\"buttons\":{},\"leftX\":{},\"leftY\":{},\"rightX\":{},\"rightY\":{},\"leftTrigger\":{},\"rightTrigger\":{}}}",
        gamepad.buttons,
        gamepad.left_x,
        gamepad.left_y,
        gamepad.right_x,
        gamepad.right_y,
        gamepad.left_trigger,
        gamepad.right_trigger
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_input_json_formats_valid_bridge_line() {
        let mut buf = Vec::new();
        let pad = GamepadState {
            buttons: 0x15,
            left_x: -32768,
            left_y: 32767,
            right_x: -1200,
            right_y: 900,
            left_trigger: 40000,
            right_trigger: 65535,
        };
        write_input_json(&mut buf, 2, pad).unwrap();
        let text = std::str::from_utf8(&buf).unwrap();
        assert!(text.ends_with('\n'));
        let parsed: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(parsed["type"], "input");
        assert_eq!(parsed["slot"], 2);
        assert_eq!(parsed["buttons"], 0x15);
        assert_eq!(parsed["leftX"], -32768);
        assert_eq!(parsed["leftY"], 32767);
        assert_eq!(parsed["rightX"], -1200);
        assert_eq!(parsed["rightY"], 900);
        assert_eq!(parsed["leftTrigger"], 40000);
        assert_eq!(parsed["rightTrigger"], 65535);
    }

    #[test]
    fn parses_slot_preference_and_hex_ids() {
        let (name, slot) = parse_slot_preference("Pixel 9 @P3").unwrap();
        assert_eq!(name, "Pixel 9");
        assert_eq!(slot.index(), 2);
        assert!(parse_slot_preference("Pixel 9").is_none());
        assert_eq!(
            decode_hex_16("00112233445566778899aabbccddeeff"),
            Some([
                0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
                0xee, 0xff
            ])
        );
        assert!(decode_hex_16("short").is_none());
    }
}
