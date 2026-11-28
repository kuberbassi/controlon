(() => {
  const root = document.documentElement;
  const toast = document.getElementById('toast');
  const themeButton = document.getElementById('theme-toggle');
  const themeLabel = document.getElementById('theme-label');
  const themeIcon = document.getElementById('theme-icon');
  const themeSelect = document.getElementById('theme-select');
  const enableDriverBtn = document.getElementById('enable-driver');
  const hostAddressChip = document.getElementById('host-address-chip');
  const hostAddressText = document.getElementById('host-address-text');
  let currentHostEndpoint = '';
  const rates = new Map();
  let currentPairingCode = '';
  let pairingExpiresAt = 0;
  let pairingStartCount = 0;
  let pairingStartConnectedCount = 0;
  let lastPairedCount = 0;
  let lastConnectedCount = 0;
  let toastTimer;
  let previousCounts = new Map();
  let previousAt = performance.now();
  let lastRenderKey = '';
  let pollTimer = null;
  let settingsState = {
    startWithWindows: false,
    startInTray: true,
    closeToTray: true,
    reduceActivityWhenIdle: true,
    portableSettings: false,
    autoCheckUpdates: true,
    installUpdatesOnRestart: true,
    theme: 'light',
  };

  const readPreference = key => { try { return localStorage.getItem(key); } catch { return null; } };
  const writePreference = (key, value) => { try { localStorage.setItem(key, value); } catch {} };
  function applyTheme(mode) {
    const dark = mode === 'dark' || (mode === 'system' && matchMedia('(prefers-color-scheme: dark)').matches);
    root.dataset.theme = dark ? 'dark' : 'light';
    themeLabel.textContent = dark ? 'Light mode' : 'Dark mode';
    themeButton.setAttribute('aria-label', `Switch to ${dark ? 'light' : 'dark'} mode`);
    themeIcon.innerHTML = dark
      ? '<path d="M20.2 15.2A8.5 8.5 0 0 1 8.8 3.8a8.7 8.7 0 1 0 11.4 11.4Z" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"/>'
      : '<circle cx="12" cy="12" r="4" stroke="currentColor" stroke-width="1.7"/><path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4 1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>';
    if (themeSelect) themeSelect.value = mode;
    document.querySelector('meta[name="theme-color"]').content = dark ? '#111714' : '#f2f5f3';
  }
  let themeMode = readPreference('controlon-theme') || 'light';
  applyTheme(themeMode);

  const invoke = window.__TAURI__?.core?.invoke;

  async function saveSettings(next) {
    settingsState = next;
    syncSwitches();
    if (!invoke) return;
    try {
      settingsState = await invoke('update_settings', { next });
      syncSwitches();
      scheduleRefresh();
    } catch (error) {
      notify(String(error));
      await loadSettings();
    }
  }

  function syncSwitches() {
    document.querySelectorAll('.switch[data-setting]').forEach(toggle => {
      const key = toggle.dataset.setting;
      toggle.setAttribute('aria-checked', String(Boolean(settingsState[key])));
    });
    if (settingsState.theme) {
      themeMode = settingsState.theme;
      writePreference('controlon-theme', themeMode);
      applyTheme(themeMode);
    }
  }

  async function loadSettings() {
    if (!invoke) return;
    try {
      settingsState = await invoke('get_settings');
      syncSwitches();
      if (settingsState.autoCheckUpdates) {
        invoke('check_for_updates', { install: false }).then(message => {
          if (String(message).includes('available')) notify(message);
        }).catch(() => {});
      }
    } catch (error) {
      console.error('ControlON settings:', error);
    }
  }

  themeButton.addEventListener('click', () => {
    themeMode = root.dataset.theme === 'dark' ? 'light' : 'dark';
    writePreference('controlon-theme', themeMode);
    applyTheme(themeMode);
    saveSettings({ ...settingsState, theme: themeMode });
  });
  themeSelect.addEventListener('change', event => {
    themeMode = event.target.value;
    writePreference('controlon-theme', themeMode);
    applyTheme(themeMode);
    saveSettings({ ...settingsState, theme: themeMode });
  });
  document.querySelectorAll('.switch[data-setting]').forEach(toggle => {
    toggle.addEventListener('click', () => {
      const key = toggle.dataset.setting;
      const nextValue = !Boolean(settingsState[key]);
      saveSettings({ ...settingsState, [key]: nextValue });
    });
  });

  document.querySelectorAll('.dock-button').forEach(button => button.addEventListener('click', () => {
    document.querySelectorAll('.dock-button').forEach(item => item.removeAttribute('aria-current'));
    button.setAttribute('aria-current', 'page');
    document.querySelectorAll('.page').forEach(section => { section.hidden = section.id !== `${button.dataset.page}-page`; });
  }));

  function notify(message) {
    toast.textContent = message; toast.classList.add('show'); clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), 4800);
  }
  const icon = '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><rect x="6" y="2.5" width="12" height="19" rx="2.2" stroke="currentColor" stroke-width="1.7"/><path d="M10 5.5h4m-3 13h2" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>';
  const arrow = '<div class="route-arrow"><svg viewBox="0 0 24 24" fill="none"><path d="M4 12h15m-6-6 6 6-6 6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg></div>';
  function rateFor(c) { return rates.get(c.slot) ?? 0; }
  function escapeHtml(text) { return String(text).replace(/[&<>"']/g, char => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[char])); }

  function render(status) {
    const controllers = status.controllers || [];
    const connected = status.connectedCount || 0;
    if (currentPairingCode && ((status.pairedCount || 0) > pairingStartCount || connected > pairingStartConnectedCount)) {
      currentPairingCode = '';
      document.getElementById('pair-dialog').close();
      notify('Phone paired. It now has its own player slot.');
    }
    lastPairedCount = status.pairedCount || 0;
    lastConnectedCount = connected;

    if (enableDriverBtn) {
      const driverText = String(status.driver || '');
      const starting = driverText.includes('Waiting') || driverText.includes('Starting');
      enableDriverBtn.hidden = Boolean(status.elevated) || Boolean(status.driverReady) || starting;
    }
    if (hostAddressChip && status.address && status.port) {
      currentHostEndpoint = `${status.address}:${status.port}`;
      hostAddressText.textContent = currentHostEndpoint;
      hostAddressChip.hidden = false;
    }
    document.getElementById('host-label').textContent = status.listening ? 'This PC · ready' : 'Host offline';
    document.getElementById('host-light').style.background = status.listening ? 'var(--green)' : '#bd655c';
    document.getElementById('slot-count').textContent = `${connected} connected · ${status.pairedCount} paired · ${controllers.length} slots`;
    document.getElementById('island-status').textContent = connected ? `This PC · ${connected} ${connected === 1 ? 'controller' : 'controllers'} connected` : 'This PC · waiting for a phone';
    document.getElementById('host-detail').textContent = `${status.driver} · ${status.address}:${status.port} · Encrypted local network`;
    document.getElementById('diagnostic-summary').textContent = `${connected} active · ${status.driver}`;

    const renderKey = JSON.stringify({
      d: status.driver,
      a: status.address,
      c: controllers.map(c => [c.slot, c.phoneId, c.name, c.connected]),
    });
    if (renderKey === lastRenderKey) {
      for (const c of controllers) {
        const rateEl = document.querySelector(`[data-rate-slot="${c.slot}"]`);
        if (rateEl && c.connected) rateEl.innerHTML = `${rateFor(c).toFixed(1)} <small>frames/s</small>`;
        const diagRateEl = document.querySelector(`[data-diag-rate-slot="${c.slot}"]`);
        if (diagRateEl && c.connected) diagRateEl.textContent = `${rateFor(c).toFixed(1)} frames/s`;
        const rumbleEl = document.querySelector(`[data-rumble-slot="${c.slot}"]`);
        if (rumbleEl && c.connected) rumbleEl.textContent = `${c.rumblePackets} packets`;
      }
      return;
    }
    lastRenderKey = renderKey;

    document.getElementById('controller-grid').innerHTML = controllers.map(c => {
      const active = c.connected;
      const name = c.name || (c.phoneId ? 'Paired phone' : 'Available');
      const frameRate = rateFor(c).toFixed(1);
      const actions = c.phoneId
        ? `<div class="controller-actions">${active ? `<button class="mini-btn" type="button" data-action="rumble" data-slot="${c.slot}">Test vibration</button><button class="mini-btn" type="button" data-action="disconnect" data-slot="${c.slot}">Disconnect</button>` : ''}<button class="mini-btn danger" type="button" data-action="forget" data-slot="${c.slot}">Forget phone</button></div>`
        : '';
      return `<article class="card controller-card"><div class="device-head"><div class="device-id"><div class="device-icon ${c.slot % 2 ? 'purple' : ''}">${icon}</div><div><div class="device-name">${escapeHtml(name)}</div><div class="device-kind">${c.phoneId ? 'Android phone' : 'No phone paired'}</div></div></div><span class="player-name">PLAYER ${c.slot + 1}</span></div><div class="device-health"><span class="connected"><i class="connected-dot" style="${active ? '' : 'background:#aab5ae;box-shadow:none'}"></i>${active ? 'Connected' : c.phoneId ? 'Paired · offline' : 'Available'}</span><span class="latency">${active ? 'Live' : '—'}</span></div><div class="metrics"><div class="metric"><div class="metric-label">Accepted input</div><div class="metric-value" data-rate-slot="${c.slot}">${active ? `${frameRate} <small>frames/s</small>` : '—'}</div></div><div class="metric"><div class="metric-label">Virtual gamepad</div><div class="metric-value">${active ? `XInput <small>slot ${c.slot + 1}</small>` : '—'}</div></div></div>${actions}</article>`;
    }).join('');

    const paired = controllers.filter(c => c.phoneId);
    document.getElementById('route-rows').innerHTML = paired.length ? paired.map(c => `<div class="route-row"><div class="route-node"><div class="route-label">PHONE · PLAYER ${c.slot + 1}</div><div class="route-name">${escapeHtml(c.name || 'Paired phone')}</div></div>${arrow}<div class="route-node pad"><div class="route-label">VIRTUAL PAD</div><div class="route-name">${c.connected ? `XInput · ${c.slot + 1}` : 'Disconnected'}</div></div>${arrow}<div class="route-node"><div class="route-label">GAME INPUT</div><div class="route-name">${c.connected ? 'Available to games' : 'Waiting for phone'}</div></div></div>`).join('') : '<div class="route-row"><div class="route-node"><div class="route-label">PAIR A PHONE</div><div class="route-name">Tap Pair phone above to scan a one-time QR code</div></div></div>';
    document.getElementById('diagnostic-rows').innerHTML = paired.map(c => `<div class="diagnostic-row"><div class="diag-device"><i class="diag-dot" style="${c.connected ? '' : 'background:#aab5ae'}"></i>${escapeHtml(c.name || `Player ${c.slot + 1}`)} · Player ${c.slot + 1}</div><div class="diag-metric"><span>Accepted input</span><strong data-diag-rate-slot="${c.slot}">${c.connected ? `${rateFor(c).toFixed(1)} frames/s` : 'No input'}</strong></div><div class="diag-metric"><span>Virtual XInput</span><strong>${c.connected ? `Controller ${c.slot + 1}` : 'Offline'}</strong></div><div class="diag-metric"><span>Game vibration</span><strong data-rumble-slot="${c.slot}">${c.connected ? `${c.rumblePackets} packets` : 'No route'}</strong></div></div>`).join('') || '<div class="diagnostic-row"><div class="diag-device">No paired phones</div><div class="diag-metric"><span>Host</span><strong>Listening</strong></div><div class="diag-metric"><span>Input</span><strong>—</strong></div><div class="diag-metric"><span>Vibration</span><strong>—</strong></div></div>';
  }

  document.getElementById('controller-grid').addEventListener('click', async event => {
    const button = event.target.closest('button[data-action]');
    if (!button || !invoke) return;
    const slot = Number(button.dataset.slot);
    const action = button.dataset.action;
    try {
      if (action === 'rumble') {
        await invoke('test_rumble', { slot });
        notify(`Sent vibration pulse to Player ${slot + 1}.`);
      } else if (action === 'disconnect') {
        await invoke('disconnect_slot', { slot });
        notify(`Disconnected Player ${slot + 1}.`);
      } else if (action === 'forget') {
        await invoke('forget_phone', { slot });
        notify(`Forgot paired phone in Player ${slot + 1}.`);
      }
      await refresh();
    } catch (error) {
      notify(String(error));
    }
  });

  if (hostAddressChip) {
    hostAddressChip.addEventListener('click', async () => {
      if (!currentHostEndpoint) return;
      try {
        await navigator.clipboard.writeText(currentHostEndpoint);
        notify(`Copied PC address: ${currentHostEndpoint}`);
      } catch {
        notify(`PC address: ${currentHostEndpoint}`);
      }
    });
  }

  if (enableDriverBtn) {
    enableDriverBtn.addEventListener('click', async () => {
      if (!invoke) return;
      enableDriverBtn.disabled = true;
      try {
        await invoke('enable_driver');
        notify('Virtual gamepad driver and firewall rule are ready.');
        await refresh();
      } catch (error) {
        notify(String(error));
      } finally {
        enableDriverBtn.disabled = false;
      }
    });
  }

  async function refresh() {
    if (!invoke) {
      document.getElementById('host-label').textContent = 'Desktop app required';
      document.getElementById('island-status').textContent = 'Live host status appears in the installed app';
      document.getElementById('slot-count').textContent = 'Not connected to a host';
      return;
    }
    try {
      const data = await invoke('get_host_status');
      const now = performance.now(); const elapsed = Math.max(1, now - previousAt);
      for (const c of data.controllers || []) {
        const prior = previousCounts.get(c.slot);
        rates.set(c.slot, prior === undefined ? 0 : Math.max(0, (c.inputFrames - prior) * 1000 / elapsed));
      }
      previousCounts = new Map((data.controllers || []).map(c => [c.slot, c.inputFrames])); previousAt = now;
      render(data);
    } catch (error) {
      document.getElementById('host-label').textContent = 'Host unavailable';
      document.getElementById('island-status').textContent = 'Could not read local host status';
      document.getElementById('slot-count').textContent = 'Retrying…';
      console.error('ControlON host status:', error);
    }
  }

  function scheduleRefresh() {
    if (pollTimer) clearInterval(pollTimer);
    const interval = (document.hidden || (settingsState.reduceActivityWhenIdle && lastConnectedCount === 0)) ? 2500 : 1000;
    pollTimer = setInterval(refresh, interval);
  }
  document.addEventListener('visibilitychange', scheduleRefresh);

  async function openPairingDialog() {
    if (!invoke) return notify('Pairing is available in the installed Windows companion.');
    try {
      const pairing = await invoke('start_pairing');
      currentPairingCode = pairing.code;
      pairingStartCount = lastPairedCount;
      pairingStartConnectedCount = lastConnectedCount;
      pairingExpiresAt = Date.now() + pairing.expiresInSeconds * 1000;
      const width = pairing.qrWidth;
      let path = '';
      pairing.qrModules.forEach((dark, index) => {
        if (dark) path += `M${index % width} ${Math.floor(index / width)}h1v1h-1z`;
      });
      document.getElementById('pair-code').innerHTML = `<svg viewBox="-2 -2 ${width + 4} ${width + 4}" role="img" aria-label="Scan to pair this phone"><path fill="#fff" d="M-2 -2h${width + 4}v${width + 4}H-2z"/><path fill="#102018" d="${path}"/></svg>`;
      document.getElementById('pair-manual').textContent = `${pairing.pcName} · ${pairing.address}:${pairing.port} · Manual code: ${pairing.code}`;
      const dialog = document.getElementById('pair-dialog');
      if (!dialog.open) dialog.showModal();
    } catch (error) { notify(`Could not start pairing: ${error}`); }
  }

  document.querySelector('.pair-button').addEventListener('click', openPairingDialog);
  document.getElementById('close-pairing').addEventListener('click', () => {
    currentPairingCode = '';
    document.getElementById('pair-dialog').close();
  });
  document.getElementById('copy-code').addEventListener('click', async () => {
    if (!currentPairingCode || Date.now() >= pairingExpiresAt) {
      await openPairingDialog();
      return;
    }
    try {
      await navigator.clipboard.writeText(currentPairingCode);
      notify('Pair code copied. Scan the QR code or paste it on your phone.');
    } catch { notify('Select the code and copy it to your phone.'); }
  });
  setInterval(() => {
    if (!currentPairingCode) return;
    const remaining = Math.max(0, Math.ceil((pairingExpiresAt - Date.now()) / 1000));
    document.getElementById('pair-address').textContent = remaining
      ? `Expires in ${remaining} seconds · keep both devices on the same Wi-Fi`
      : 'QR expired · click Refresh QR for a new code.';
    document.getElementById('copy-code').textContent = remaining ? 'Copy code' : 'Refresh QR';
  }, 250);

  document.getElementById('update-check').addEventListener('click', async () => {
    if (!invoke) return notify('Update checks run inside the installed desktop app.');
    const btn = document.getElementById('update-check');
    btn.disabled = true;
    btn.textContent = 'Checking…';
    try {
      const result = await invoke('check_for_updates', { install: Boolean(settingsState.installUpdatesOnRestart) });
      notify(result);
    } catch (error) {
      notify(String(error));
    } finally {
      btn.disabled = false;
      btn.textContent = 'Check now';
    }
  });

  document.addEventListener('click', event => {
    const link = event.target.closest('a[target="_blank"]');
    if (!link || !invoke) return;
    event.preventDefault();
    invoke('open_external_url', { url: link.href }).catch(err => notify(String(err)));
  });

  loadSettings();
  refresh().then(scheduleRefresh);
})();
