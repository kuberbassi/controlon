(() => {
  const root = document.documentElement;
  const toast = document.getElementById('toast');
  const themeButton = document.getElementById('theme-toggle');
  const themeLabel = document.getElementById('theme-label');
  const themeIcon = document.getElementById('theme-icon');
  const themeSelect = document.getElementById('theme-select');
  const rates = new Map();
  let currentPairingCode = '';
  let toastTimer;
  let previousCounts = new Map();
  let previousAt = performance.now();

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
  themeButton.addEventListener('click', () => {
    themeMode = root.dataset.theme === 'dark' ? 'light' : 'dark';
    writePreference('controlon-theme', themeMode); applyTheme(themeMode);
  });
  themeSelect.addEventListener('change', event => {
    themeMode = event.target.value; writePreference('controlon-theme', themeMode); applyTheme(themeMode);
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
  const invoke = window.__TAURI__?.core?.invoke;
  const icon = '<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><rect x="6" y="2.5" width="12" height="19" rx="2.2" stroke="currentColor" stroke-width="1.7"/><path d="M10 5.5h4m-3 13h2" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/></svg>';
  const arrow = '<div class="route-arrow"><svg viewBox="0 0 24 24" fill="none"><path d="M4 12h15m-6-6 6 6-6 6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"/></svg></div>';
  function rateFor(c) { return rates.get(c.slot) ?? 0; }
  function render(status) {
    const controllers = status.controllers || [];
    const connected = status.connectedCount || 0;
    document.getElementById('host-label').textContent = status.listening ? 'This PC · ready' : 'Host offline';
    document.getElementById('host-light').style.background = status.listening ? 'var(--green)' : '#bd655c';
    document.getElementById('slot-count').textContent = `${connected} connected · ${status.pairedCount} paired · ${controllers.length} slots`;
    document.getElementById('island-status').textContent = connected ? `This PC · ${connected} ${connected === 1 ? 'controller' : 'controllers'} connected` : 'This PC · waiting for a phone';
    document.getElementById('host-detail').textContent = `${status.driver} · ${status.address}:${status.port} · Encrypted local network`;
    document.getElementById('diagnostic-summary').textContent = `${connected} active · ${status.driver}`;
    const bySlot = new Map(controllers.map(c => [c.slot, c]));
    document.getElementById('controller-grid').innerHTML = controllers.map(c => {
      const active = c.connected;
      const name = c.name || (c.phoneId ? 'Paired phone' : 'Available');
      const frameRate = rateFor(c).toFixed(1);
      return `<article class="card controller-card"><div class="device-head"><div class="device-id"><div class="device-icon ${c.slot % 2 ? 'purple' : ''}">${icon}</div><div><div class="device-name">${escapeHtml(name)}</div><div class="device-kind">${c.phoneId ? 'Android phone' : 'No phone paired'}</div></div></div><span class="player-name">PLAYER ${c.slot + 1}</span></div><div class="device-health"><span class="connected"><i class="connected-dot" style="${active ? '' : 'background:#aab5ae;box-shadow:none'}"></i>${active ? 'Connected' : c.phoneId ? 'Paired · offline' : 'Available'}</span><span class="latency">${active ? 'Live' : '—'}</span></div><div class="metrics"><div class="metric"><div class="metric-label">Accepted input</div><div class="metric-value">${active ? `${frameRate} <small>frames/s</small>` : '—'}</div></div><div class="metric"><div class="metric-label">Virtual gamepad</div><div class="metric-value">${active ? `XInput <small>slot ${c.slot + 1}</small>` : '—'}</div></div></div></article>`;
    }).join('');
    const paired = controllers.filter(c => c.phoneId);
    document.getElementById('route-rows').innerHTML = paired.length ? paired.map(c => `<div class="route-row"><div class="route-node"><div class="route-label">PHONE · PLAYER ${c.slot + 1}</div><div class="route-name">${escapeHtml(c.name || 'Paired phone')}</div></div>${arrow}<div class="route-node pad"><div class="route-label">VIRTUAL PAD</div><div class="route-name">${c.connected ? `XInput · ${c.slot + 1}` : 'Disconnected'}</div></div>${arrow}<div class="route-node"><div class="route-label">GAME INPUT</div><div class="route-name">${c.connected ? 'Available to games' : 'Waiting for phone'}</div></div></div>`).join('') : '<div class="route-row"><div class="route-node"><div class="route-label">PAIR A PHONE</div><div class="route-name">Use the button above to get a one-time code</div></div></div>';
    document.getElementById('diagnostic-rows').innerHTML = controllers.filter(c => c.phoneId).map(c => `<div class="diagnostic-row"><div class="diag-device"><i class="diag-dot" style="${c.connected ? '' : 'background:#aab5ae'}"></i>${escapeHtml(c.name || `Player ${c.slot + 1}`)} · Player ${c.slot + 1}</div><div class="diag-metric"><span>Accepted input</span><strong>${c.connected ? `${rateFor(c).toFixed(1)} frames/s` : 'No input'}</strong></div><div class="diag-metric"><span>Virtual XInput</span><strong>${c.connected ? `Controller ${c.slot + 1}` : 'Offline'}</strong></div><div class="diag-metric"><span>Game vibration</span><strong>${c.connected ? `${c.rumblePackets} packets` : 'No route'}</strong></div></div>`).join('') || '<div class="diagnostic-row"><div class="diag-device">No paired phones</div><div class="diag-metric"><span>Host</span><strong>Listening</strong></div><div class="diag-metric"><span>Input</span><strong>—</strong></div><div class="diag-metric"><span>Vibration</span><strong>—</strong></div></div>';
  }
  function escapeHtml(text) { return String(text).replace(/[&<>"']/g, char => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[char])); }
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
  document.querySelector('.pair-button').addEventListener('click', async () => {
    if (!invoke) return notify('Pairing is available in the installed Windows companion.');
    try {
      const pairing = await invoke('start_pairing');
      currentPairingCode = pairing.code;
      document.getElementById('pair-code').textContent = pairing.code;
      document.getElementById('pair-address').textContent = `PC address: ${pairing.address}:${pairing.port} · Expires in ${pairing.expiresInSeconds} seconds`;
      document.getElementById('pair-dialog').showModal();
    } catch (error) { notify(`Could not start pairing: ${error}`); }
  });
  document.getElementById('close-pairing').addEventListener('click', () => document.getElementById('pair-dialog').close());
  document.getElementById('copy-code').addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(currentPairingCode);
      document.getElementById('pair-dialog').close(); notify('Pair code copied. It expires after two minutes.');
    } catch { notify('Select the code and copy it to your phone.'); }
  });
  document.getElementById('update-check').addEventListener('click', () => notify('Updates are installed with the signed desktop package and matching Rust core.'));
  document.querySelectorAll('.switch').forEach(toggle => toggle.disabled = true);
  refresh(); setInterval(refresh, 500);
})();
