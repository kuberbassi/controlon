(() => {
  const root = document.documentElement;
  const toast = document.getElementById('toast');
  const toastMessage = document.getElementById('toast-message');
  const toastDismiss = document.getElementById('toast-dismiss');
  const themeButton = document.getElementById('theme-toggle');
  const themeLabel = document.getElementById('theme-label');
  const themeIcon = document.getElementById('theme-icon');
  const moreSettingsToggle = document.getElementById('more-settings-toggle');
  const settingsDialog = document.getElementById('settings-dialog');
  const closeSettingsButton = document.getElementById('close-settings');
  const launchStyleControl = document.getElementById('launch-style-control');
  const launchStyleTrigger = document.getElementById('launch-style-trigger');
  const launchStyleMenu = document.getElementById('launch-style-menu');
  const launchStyleValue = document.getElementById('launch-style-value');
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
  let pairingTimer = null;
  let isMinimized = false;
  let wasDormant = false;
  let updateBusy = false;
  let availableUpdate = null;
  let updateStatusMessage = 'Updates are verified first.';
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
    themeIcon.textContent = dark ? 'light_mode' : 'dark_mode';
    document.querySelector('meta[name="theme-color"]').content = dark ? '#15121b' : '#f5f2fa';
  }
  let themeMode = readPreference('controlon-theme') || 'light';
  applyTheme(themeMode);

  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  const duplicateStartupRow = document.getElementById('duplicate-startup-row');
  const fixDuplicateStartupBtn = document.getElementById('fix-duplicate-startup');
  const updateStatusText = document.getElementById('update-status-text');
  const updateInstallBtn = document.getElementById('update-install');
  const updateCheckBtn = document.getElementById('update-check');
  const versionLabel = document.getElementById('app-version');
  if (invoke && versionLabel) {
    invoke('get_app_version').then(version => {
      versionLabel.textContent = version;
    }).catch(error => {
      console.error('ControlON version:', error);
      versionLabel.textContent = 'Unavailable';
    });
  } else if (versionLabel) {
    versionLabel.textContent = 'Unavailable';
  }

  async function refreshStartupDiagnostics() {
    if (!invoke || !duplicateStartupRow) return;
    try {
      const diag = await invoke('get_startup_diagnostics');
      duplicateStartupRow.hidden = !diag?.hasDuplicateMachineEntry;
    } catch {}
  }

  function renderUpdateState(statusMsg) {
    if (statusMsg !== undefined) {
      updateStatusMessage = statusMsg;
    } else if (availableUpdate && !updateBusy) {
      updateStatusMessage = `Update v${availableUpdate.latestVersion} is ready to install.`;
    }
    if (updateStatusText) {
      updateStatusText.textContent = updateStatusMessage;
    }
    if (updateInstallBtn) {
      updateInstallBtn.hidden = !availableUpdate;
      updateInstallBtn.disabled = updateBusy;
    }
    if (updateCheckBtn) {
      updateCheckBtn.disabled = updateBusy;
    }
  }

  async function saveSettings(next) {
    settingsState = next;
    syncSwitches();
    if (!invoke) return;
    try {
      settingsState = await invoke('update_settings', { next });
      syncSwitches();
      refreshStartupDiagnostics();
      scheduleRefresh();
    } catch (error) {
      notify(String(error));
      await loadSettings();
    }
  }

  function setLaunchStyleOpen(open, focusOption = false) {
    if (!launchStyleTrigger || !launchStyleMenu) return;
    launchStyleTrigger.setAttribute('aria-expanded', String(open));
    launchStyleMenu.hidden = !open;
    if (open && focusOption) {
      const option = launchStyleMenu.querySelector('[aria-selected="true"]') ||
        launchStyleMenu.querySelector('[role="option"]');
      option?.focus();
    } else if (!open && focusOption) {
      launchStyleTrigger.focus();
    }
  }

  function syncLaunchStyle() {
    if (!launchStyleTrigger || !launchStyleMenu || !launchStyleValue) return;
    const selectedValue = String(Boolean(settingsState.startInTray));
    let selectedLabel = '';
    launchStyleMenu.querySelectorAll('[role="option"]').forEach(option => {
      const selected = option.dataset.value === selectedValue;
      option.setAttribute('aria-selected', String(selected));
      if (selected) selectedLabel = option.textContent.trim();
    });
    launchStyleValue.textContent = selectedLabel;
    launchStyleTrigger.setAttribute('aria-valuetext', selectedLabel);
  }

  function syncSwitches() {
    document.querySelectorAll('.switch[data-setting]').forEach(toggle => {
      const key = toggle.dataset.setting;
      const value = key === 'automaticUpdates'
        ? Boolean(settingsState.autoCheckUpdates && settingsState.installUpdatesOnRestart)
        : Boolean(settingsState[key]);
      toggle.setAttribute('aria-checked', String(value));
    });
    const startupModeRow = document.getElementById('startup-mode-row');
    if (startupModeRow) {
      startupModeRow.hidden = !settingsState.startWithWindows;
      if (startupModeRow.hidden) setLaunchStyleOpen(false);
    }
    syncLaunchStyle();
    if (settingsState.theme) {
      themeMode = settingsState.theme;
      writePreference('controlon-theme', themeMode);
      applyTheme(themeMode);
    }
  }

  syncSwitches();

  async function loadSettings() {
    if (!invoke) return;
    try {
      settingsState = await invoke('get_settings');
      syncSwitches();
      refreshStartupDiagnostics();
      invoke('get_update_status').then(info => {
        if (info && info.updateAvailable) {
          availableUpdate = info;
          renderUpdateState();
        }
      }).catch(() => {});
    } catch (error) {
      console.error('ControlON settings:', error);
      notify(`Could not load desktop settings: ${error}`);
    }
  }

  themeButton.addEventListener('click', () => {
    themeMode = root.dataset.theme === 'dark' ? 'light' : 'dark';
    writePreference('controlon-theme', themeMode);
    applyTheme(themeMode);
    saveSettings({ ...settingsState, theme: themeMode });
  });
  document.querySelectorAll('.switch[data-setting]').forEach(toggle => {
    toggle.addEventListener('click', () => {
      const key = toggle.dataset.setting;
      const currentValue = key === 'automaticUpdates'
        ? Boolean(settingsState.autoCheckUpdates && settingsState.installUpdatesOnRestart)
        : Boolean(settingsState[key]);
      const nextValue = !currentValue;
      if (key === 'automaticUpdates') {
        saveSettings({
          ...settingsState,
          autoCheckUpdates: nextValue,
          installUpdatesOnRestart: nextValue,
        });
        return;
      }
      saveSettings({ ...settingsState, [key]: nextValue });
    });
  });

  if (launchStyleControl && launchStyleTrigger && launchStyleMenu) {
    launchStyleTrigger.addEventListener('click', () => {
      setLaunchStyleOpen(launchStyleTrigger.getAttribute('aria-expanded') !== 'true', true);
    });
    launchStyleMenu.addEventListener('click', event => {
      const option = event.target.closest('[role="option"]');
      if (!option) return;
      saveSettings({ ...settingsState, startInTray: option.dataset.value === 'true' });
      setLaunchStyleOpen(false, true);
    });
    launchStyleTrigger.addEventListener('keydown', event => {
      if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        setLaunchStyleOpen(true, true);
      } else if (event.key === 'Escape' && launchStyleTrigger.getAttribute('aria-expanded') === 'true') {
        event.preventDefault();
        setLaunchStyleOpen(false);
      }
    });
    launchStyleMenu.addEventListener('keydown', event => {
      const options = Array.from(launchStyleMenu.querySelectorAll('[role="option"]'));
      const index = options.indexOf(document.activeElement);
      if (event.key === 'Escape') {
        event.preventDefault();
        setLaunchStyleOpen(false, true);
      } else if (event.key === 'Tab') {
        setLaunchStyleOpen(false);
      } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp' || event.key === 'Home' || event.key === 'End') {
        event.preventDefault();
        const nextIndex = event.key === 'Home' ? 0
          : event.key === 'End' ? options.length - 1
            : (index + (event.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length;
        options[nextIndex]?.focus();
      } else if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        options[index]?.click();
      }
    });
    document.addEventListener('pointerdown', event => {
      if (launchStyleTrigger.getAttribute('aria-expanded') === 'true' &&
          !launchStyleControl.contains(event.target)) {
        setLaunchStyleOpen(false);
      }
    });
  }

  function notify(message) {
    toastMessage.textContent = String(message);
    toast.classList.add('show');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => toast.classList.remove('show'), 4800);
  }
  toastDismiss.addEventListener('click', () => {
    clearTimeout(toastTimer);
    toast.classList.remove('show');
  });
  const phoneIcon = '<span class="material-symbols-rounded" aria-hidden="true">smartphone</span>';
  function rateFor(c) { return rates.get(c.slot) ?? 0; }
  function escapeHtml(text) { return String(text).replace(/[&<>"']/g, char => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[char])); }

  function render(status) {
    const controllers = status.controllers || [];
    const slots = Array.from({ length: 4 }, (_, slot) =>
      controllers.find(controller => controller.slot === slot) ||
      { slot, connected: false, phoneId: null, name: '' },
    );
    const connected = status.connectedCount || 0;
    root.dataset.connected = connected > 0 ? 'true' : 'false';
    if (currentPairingCode && ((status.pairedCount || 0) > pairingStartCount || connected > pairingStartConnectedCount)) {
      stopPairingCountdown();
      document.getElementById('pair-dialog').close();
      notify('Phone paired. It now has its own player slot.');
    }
    lastPairedCount = status.pairedCount || 0;
    lastConnectedCount = connected;

    if (enableDriverBtn) {
      const driverText = String(status.driver || '');
      const starting = driverText.includes('Waiting') || driverText.includes('Starting');
      enableDriverBtn.hidden = Boolean(status.appUnavailable) || Boolean(status.elevated) || Boolean(status.driverReady) || starting;
    }
    if (hostAddressChip) {
      if (status.address && status.port) {
        currentHostEndpoint = `${status.address}:${status.port}`;
        hostAddressText.textContent = currentHostEndpoint;
        hostAddressChip.hidden = false;
      } else {
        hostAddressChip.hidden = true;
      }
    }
    document.getElementById('host-label').textContent = status.appUnavailable
      ? 'Preview mode'
      : status.listening ? 'PC ready' : 'Host offline';
    document.getElementById('host-light').style.background = status.appUnavailable
      ? 'var(--outline)'
      : status.listening ? 'var(--success)' : 'var(--error)';
    document.getElementById('slot-count').textContent = status.appUnavailable
      ? 'Four player slots · install the desktop app to connect'
      : `${connected} connected · ${status.pairedCount || 0} paired · 4 player slots`;
    document.getElementById('host-detail').textContent = status.appUnavailable
      ? 'Install the Windows companion to view local network status and pair phones.'
      : status.address && status.port
        ? `${status.address}:${status.port} · Encrypted local network`
        : 'Waiting for the local network host.';
    document.getElementById('driver-detail').textContent = status.appUnavailable
      ? 'Desktop app required'
      : status.driver || 'ViGEmBus status unavailable';

    const renderKey = JSON.stringify({
      d: status.driver,
      a: status.address,
      c: slots.map(c => [c.slot, c.phoneId, c.name, c.connected]),
    });
    if (renderKey === lastRenderKey) {
      for (const c of slots) {
        const rateEl = document.querySelector(`[data-rate-slot="${c.slot}"]`);
        if (rateEl && c.connected) rateEl.innerHTML = `${rateFor(c).toFixed(1)} <small>frames/s</small>`;
      }
      return;
    }
    lastRenderKey = renderKey;

    document.getElementById('controller-grid').innerHTML = slots.map(c => {
      const active = c.connected;
      const name = c.name || (c.phoneId ? 'Paired phone' : 'Available');
      const frameRate = rateFor(c).toFixed(1);
      const actions = c.phoneId
        ? `<div class="controller-actions">${active ? `<button class="mini-btn" type="button" data-action="rumble" data-slot="${c.slot}">Test vibration</button><button class="mini-btn" type="button" data-action="disconnect" data-slot="${c.slot}">Disconnect</button>` : ''}<button class="mini-btn danger" type="button" data-action="forget" data-slot="${c.slot}">Forget phone</button></div>`
        : '';
      return `
        <article class="card controller-card">
          <span class="controller-watermark" aria-hidden="true"></span>
          <div class="device-head">
            <div class="device-id">
              <div class="device-icon">${phoneIcon}</div>
              <div>
                <div class="device-name">${escapeHtml(name)}</div>
                <div class="device-kind">${c.phoneId ? 'Android phone' : 'Ready to pair'}</div>
              </div>
            </div>
            <span class="player-name">PLAYER ${c.slot + 1}</span>
          </div>
          <div class="device-health">
            <span class="connected"><i class="connected-dot" style="${active ? '' : 'background:var(--outline);box-shadow:none'}"></i>${active ? 'Connected' : c.phoneId ? 'Paired · offline' : 'Available'}</span>
            <span class="latency">${active ? 'Live' : 'Idle'}</span>
          </div>
          <div class="metrics">
            <div class="metric">
              <div class="metric-label">Accepted input</div>
              <div class="metric-value" data-rate-slot="${c.slot}">${active ? `${frameRate} <small>frames/s</small>` : '—'}</div>
            </div>
            <div class="metric">
              <div class="metric-label">Virtual gamepad</div>
              <div class="metric-value">${active ? `XInput <small>slot ${c.slot + 1}</small>` : 'XInput ready'}</div>
            </div>
          </div>
          ${actions}
        </article>`;
    }).join('');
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

  if (moreSettingsToggle && settingsDialog && closeSettingsButton) {
    moreSettingsToggle.addEventListener('click', () => settingsDialog.showModal());
    closeSettingsButton.addEventListener('click', () => settingsDialog.close());
    settingsDialog.addEventListener('close', () => moreSettingsToggle.focus());
    settingsDialog.addEventListener('keydown', event => {
      if (event.key === 'Escape') {
        event.preventDefault();
        settingsDialog.close();
      }
    });
  }

  async function refresh() {
    if (!invoke) {
      render({
        appUnavailable: true,
        controllers: [],
        connectedCount: 0,
        pairedCount: 0,
        listening: false,
        driverReady: false,
        elevated: false,
      });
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
      document.getElementById('slot-count').textContent = 'Retrying…';
      console.error('ControlON host status:', error);
    }
  }

  function scheduleRefresh() {
    if (pollTimer) {
      clearInterval(pollTimer);
      pollTimer = null;
    }
    const dormant = document.hidden || isMinimized;
    root.dataset.minimized = dormant ? 'true' : 'false';
    if (dormant) {
      wasDormant = true;
      return;
    }
    if (wasDormant) {
      wasDormant = false;
      refresh();
    }
    const interval = (settingsState.reduceActivityWhenIdle && lastConnectedCount === 0) ? 2500 : 1000;
    pollTimer = setInterval(refresh, interval);
  }
  document.addEventListener('visibilitychange', scheduleRefresh);
  if (listen) {
    listen('main-minimized', event => {
      isMinimized = Boolean(event.payload);
      scheduleRefresh();
    }).catch(() => {});
    listen('update-checking', event => {
      updateBusy = Boolean(event.payload);
      if (updateCheckBtn) updateCheckBtn.textContent = updateBusy ? 'Checking…' : 'Check now';
      renderUpdateState(updateBusy ? 'Checking GitHub Releases…' : undefined);
    }).catch(() => {});
    listen('update-checked', event => {
      availableUpdate = event.payload && event.payload.updateAvailable ? event.payload : null;
      renderUpdateState(availableUpdate ? `Update v${availableUpdate.latestVersion} is ready to install.` : 'You are on the latest version.');
    }).catch(() => {});
    listen('update-available', event => {
      availableUpdate = event.payload || null;
      renderUpdateState(availableUpdate ? `Update v${availableUpdate.latestVersion} is ready to install.` : undefined);
    }).catch(() => {});
    listen('update-installing', event => {
      updateBusy = Boolean(event.payload);
      if (updateCheckBtn) updateCheckBtn.textContent = 'Check now';
      renderUpdateState(updateBusy ? 'Preparing update…' : undefined);
    }).catch(() => {});
    listen('update-progress', event => {
      const p = event.payload || {};
      if (p.stage === 'downloading') {
        renderUpdateState(`Downloading update… ${p.percent ?? 0}%`);
      } else if (p.stage === 'verifying') {
        renderUpdateState('Verifying update signature…');
      } else if (p.stage === 'installing') {
        renderUpdateState('Installing update and restarting…');
      }
    }).catch(() => {});
    listen('update-error', event => {
      updateBusy = false;
      if (updateCheckBtn) updateCheckBtn.textContent = 'Check now';
      renderUpdateState(String(event.payload || 'Update failed.'));
    }).catch(() => {});
  }

  function updatePairingCountdown() {
    if (!currentPairingCode) return;
    const remaining = Math.max(0, Math.ceil((pairingExpiresAt - Date.now()) / 1000));
    document.getElementById('pair-address').textContent = remaining
      ? `Expires in ${remaining} seconds · keep both devices on the same Wi-Fi`
      : 'QR expired · click Refresh QR for a new code.';
    document.getElementById('copy-code').textContent = remaining ? 'Copy code' : 'Refresh QR';
    if (remaining === 0 && pairingTimer) {
      clearInterval(pairingTimer);
      pairingTimer = null;
    }
  }

  function stopPairingCountdown() {
    currentPairingCode = '';
    if (pairingTimer) {
      clearInterval(pairingTimer);
      pairingTimer = null;
    }
  }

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
      document.getElementById('pair-code').innerHTML = `<svg viewBox="-2 -2 ${width + 4} ${width + 4}" role="img" aria-label="Scan to pair this phone"><path fill="#fff" d="M-2 -2h${width + 4}v${width + 4}H-2z"/><path fill="#211c2b" d="${path}"/></svg>`;
      document.getElementById('pair-manual').textContent = `${pairing.pcName} · ${pairing.address}:${pairing.port} · Manual code: ${pairing.code}`;
      const dialog = document.getElementById('pair-dialog');
      if (!dialog.open) dialog.showModal();
      updatePairingCountdown();
      if (pairingTimer) clearInterval(pairingTimer);
      pairingTimer = setInterval(updatePairingCountdown, 250);
    } catch (error) { notify(`Could not start pairing: ${error}`); }
  }

  document.querySelector('.pair-button').addEventListener('click', openPairingDialog);
  document.getElementById('close-pairing').addEventListener('click', () => {
    stopPairingCountdown();
    document.getElementById('pair-dialog').close();
  });
  document.getElementById('pair-dialog').addEventListener('close', stopPairingCountdown);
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

  if (fixDuplicateStartupBtn) {
    fixDuplicateStartupBtn.addEventListener('click', async () => {
      if (!invoke) return;
      fixDuplicateStartupBtn.disabled = true;
      try {
        await invoke('fix_duplicate_startup');
        await refreshStartupDiagnostics();
        notify('Removed the duplicate system startup entry.');
      } catch (error) {
        notify(String(error));
      } finally {
        fixDuplicateStartupBtn.disabled = false;
      }
    });
  }

  if (updateInstallBtn) {
    updateInstallBtn.addEventListener('click', async () => {
      if (!invoke) return;
      updateBusy = true;
      renderUpdateState('Downloading verified update…');
      try {
        await invoke('install_update');
      } catch (error) {
        notify(String(error));
        updateBusy = false;
        renderUpdateState(String(error));
      }
    });
  }

  updateCheckBtn.addEventListener('click', async () => {
    if (!invoke) return notify('Update checks run inside the installed desktop app.');
    updateBusy = true;
    updateCheckBtn.textContent = 'Checking…';
    renderUpdateState('Checking GitHub Releases…');
    try {
      const result = await invoke('check_for_updates', {
        install: Boolean(settingsState.autoCheckUpdates && settingsState.installUpdatesOnRestart),
      });
      if (result && typeof result === 'object') {
        availableUpdate = result.info && result.info.updateAvailable ? result.info : null;
        notify(result.message);
        renderUpdateState(result.status === 'up-to-date' ? 'You are on the latest version.' : result.message);
      } else {
        notify(result);
      }
    } catch (error) {
      notify(String(error));
      renderUpdateState(String(error));
    } finally {
      updateBusy = false;
      updateCheckBtn.textContent = 'Check now';
      renderUpdateState();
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
