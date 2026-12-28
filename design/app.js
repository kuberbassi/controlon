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
  let hostAddressVisible = false;
  let currentPairingEndpoint = '';
  let pairingRequest = 0;
  let pairingLoading = false;
  let currentPairingCode = '';
  let pairingExpiresAt = 0;
  let lastConnectedCount = 0;
  let toastTimer;
  let lastRenderKey = '';
  let pollTimer = null;
  let pairingTimer = null;
  let isMinimized = false;
  let wasDormant = false;
  let updateBusy = false;
  let availableUpdate = null;
  let updateStatusMessage = 'Updates are verified first';
  let settingsState = {
    startWithWindows: true,
    startInTray: true,
    closeToTray: true,
    reduceActivityWhenIdle: true,
    portableSettings: false,
    autoUpdate: true,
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
    document.querySelector('meta[name="theme-color"]').content = dark ? '#131118' : '#f6f4fa';
  }
  let themeMode = readPreference('controlon-theme') || 'light';
  settingsState.theme = themeMode;
  applyTheme(themeMode);

  const invoke = window.__TAURI__?.core?.invoke;
  const listen = window.__TAURI__?.event?.listen;
  let settingsReady = !invoke;
  let loadingSettings = false;
  let settingsRevision = 0;
  let settingsQueue = Promise.resolve();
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

  function saveSettings(next) {
    if (!settingsReady) return;
    settingsState = next;
    syncSwitches();
    if (!invoke) return;

    // Preserve the user's newest selection while an earlier save is still in flight.
    const revision = ++settingsRevision;
    settingsQueue = settingsQueue.then(async () => {
      try {
        const saved = await invoke('update_settings', { next });
        if (revision !== settingsRevision) return;
        settingsState = saved;
        syncSwitches();
        refreshStartupDiagnostics();
        scheduleRefresh();
      } catch (error) {
        notify(String(error));
        if (revision === settingsRevision) await loadSettings();
      }
    });
    return settingsQueue;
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
      const value = Boolean(settingsState[key]);
      toggle.setAttribute('aria-checked', String(value));
      toggle.disabled = !settingsReady;
    });
    const startupModeRow = document.getElementById('startup-mode-row');
    if (startupModeRow) {
      startupModeRow.hidden = !settingsState.startWithWindows;
      if (startupModeRow.hidden) setLaunchStyleOpen(false);
    }
    syncLaunchStyle();
    themeButton.disabled = !settingsReady;
    launchStyleTrigger.disabled = !settingsReady;
    if (settingsState.theme) {
      themeMode = settingsState.theme;
      writePreference('controlon-theme', themeMode);
      applyTheme(themeMode);
    }
  }

  syncSwitches();

  async function loadSettings() {
    if (!invoke || loadingSettings) return;
    loadingSettings = true;
    settingsReady = false;
    syncSwitches();
    try {
      settingsState = await invoke('get_settings');
      settingsReady = true;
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
    } finally {
      loadingSettings = false;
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
      const nextValue = !Boolean(settingsState[key]);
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
  function escapeHtml(text) { return String(text).replace(/[&<>"']/g, char => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[char])); }

  function render(status, requestCode = currentPairingCode) {
    const controllers = status.controllers || [];
    const slots = Array.from({ length: 4 }, (_, slot) =>
      controllers.find(controller => controller.slot === slot) ||
      { slot, connected: false, phoneId: null, name: '' },
    );
    const connected = status.connectedCount || 0;
    root.dataset.connected = connected > 0 ? 'true' : 'false';
    if (currentPairingCode && requestCode === currentPairingCode && status.pairingCompleted &&
        document.getElementById('pair-dialog').open) {
      closePairingDialog();
      notify('Phone paired successfully.');
    }
    lastConnectedCount = connected;

    if (enableDriverBtn) {
      const driverText = String(status.driver || '');
      const starting = driverText.includes('Waiting') || driverText.includes('Starting');
      enableDriverBtn.hidden = Boolean(status.appUnavailable) || Boolean(status.elevated) || Boolean(status.driverReady) || starting;
    }
    currentHostEndpoint = status.address && status.port ? `${status.address}:${status.port}` : '';
    hostAddressChip.hidden = !currentHostEndpoint;
    if (!currentHostEndpoint) hostAddressVisible = false;
    renderHostAddress();
    document.getElementById('host-label').textContent = status.appUnavailable
      ? 'Preview mode'
      : status.listening ? 'PC ready' : 'Host offline';
    document.getElementById('host-light').style.background = status.appUnavailable
      ? 'var(--outline)'
      : status.listening ? 'var(--success)' : 'var(--error)';
    document.getElementById('slot-count').textContent = status.appUnavailable
      ? 'Four player slots'
      : `${connected} of 4 connected \u00b7 ${status.pairedCount || 0} paired`;
    document.getElementById('host-detail').textContent = status.listening
      ? 'Encrypted local network'
      : 'Waiting for local network';
    document.getElementById('driver-detail').textContent = status.appUnavailable
      ? 'Desktop app required'
      : status.driverReady ? 'Ready' : /Waiting|Starting/.test(status.driver || '') ? 'Starting' : 'Needs attention';
    document.getElementById('driver-detail').title = status.driver || '';

    const renderKey = JSON.stringify(slots.map(c => [c.slot, c.phoneId, c.name, c.connected]));
    if (renderKey === lastRenderKey) return;
    lastRenderKey = renderKey;

    document.getElementById('controller-grid').innerHTML = slots.map(c => {
      const active = c.connected;
      const name = c.name || (c.phoneId ? 'Paired phone' : 'Available');
      const actions = c.phoneId
        ? `<div class="controller-actions">${active ? `<button class="mini-btn" type="button" data-action="rumble" data-slot="${c.slot}">Test vibration</button><button class="mini-btn" type="button" data-action="disconnect" data-slot="${c.slot}">Disconnect</button>` : ''}<button class="mini-btn danger" type="button" data-action="forget" data-slot="${c.slot}">Forget phone</button></div>`
        : '';
      const dotClass = active ? 'connected-dot is-live' : c.phoneId ? 'connected-dot is-paired' : 'connected-dot';
      const cardClass = active ? 'card controller-card is-live' : c.phoneId ? 'card controller-card' : 'card controller-card is-empty';
      return `
        <article class="${cardClass}">
          <div class="device-head">
            <div class="device-id">
              <div class="device-icon">${phoneIcon}</div>
              <div class="device-meta">
                <div class="device-name">${escapeHtml(name)}</div>
                <div class="device-kind">${c.phoneId ? 'Android phone' : 'Player slot'}</div>
              </div>
            </div>
            <span class="player-name">P${c.slot + 1}</span>
          </div>
          <div class="device-health">
            <span class="connected"><i class="${dotClass}"></i>${active ? 'Connected' : c.phoneId ? 'Paired, offline' : 'Ready to pair'}</span>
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

  function renderHostAddress() {
    hostAddressText.textContent = hostAddressVisible ? currentHostEndpoint : 'Show IP';
    hostAddressChip.setAttribute('aria-pressed', String(hostAddressVisible));
    hostAddressChip.title = hostAddressVisible ? 'Hide PC address' : 'Show PC address';
    document.getElementById('host-address-slash').setAttribute('visibility', hostAddressVisible ? 'visible' : 'hidden');
    document.getElementById('copy-host-address').hidden = !hostAddressVisible;
  }
  function hideHostAddress() {
    hostAddressVisible = false;
    renderHostAddress();
  }
  hostAddressChip.addEventListener('click', () => {
    if (!currentHostEndpoint) return;
    hostAddressVisible = !hostAddressVisible;
    renderHostAddress();
  });
  document.getElementById('copy-host-address').addEventListener('click', async () => {
    if (!hostAddressVisible) return;
    try {
      await navigator.clipboard.writeText(currentHostEndpoint);
      notify('PC address copied.');
    } catch { notify('Could not copy the PC address.'); }
  });
  window.addEventListener('blur', hideHostAddress);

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
    moreSettingsToggle.addEventListener('click', () => {
      settingsDialog.showModal();
      if (!settingsReady) loadSettings();
    });
    closeSettingsButton.addEventListener('click', () => settingsDialog.close());
    settingsDialog.addEventListener('close', () => {
      setLaunchStyleOpen(false);
      moreSettingsToggle.focus();
    });
    settingsDialog.addEventListener('keydown', event => {
      if (event.key === 'Escape' && !event.defaultPrevented) {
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
      const requestCode = currentPairingCode;
      const data = await invoke('get_host_status');
      render(data, requestCode);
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
      hideHostAddress();
      if (document.getElementById('pair-dialog').open) closePairingDialog();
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
        renderUpdateState('Verifying update checksum…');
      } else if (p.stage === 'launching' || p.stage === 'installing') {
        renderUpdateState('Installing update and restarting…');
      }
    }).catch(() => {});
    listen('update-error', event => {
      updateBusy = false;
      if (updateCheckBtn) updateCheckBtn.textContent = 'Check now';
      renderUpdateState(String(event.payload || 'Update failed.'));
    }).catch(() => {});
  }

  const pairDialog = document.getElementById('pair-dialog');
  const pairCode = document.getElementById('pair-code');
  const pairAddress = document.getElementById('pair-address');
  const refreshPairing = document.getElementById('refresh-pairing');
  const manualPairing = document.getElementById('manual-pairing');
  function renderManualPairing() {
    const visible = manualPairing.open && Boolean(currentPairingCode) && Date.now() < pairingExpiresAt;
    document.getElementById('pair-manual-address').textContent = visible ? currentPairingEndpoint : '';
    document.getElementById('pair-manual').textContent = visible ? currentPairingCode : '';
    document.getElementById('copy-address').disabled = !visible;
    document.getElementById('copy-code').disabled = !visible;
  }
  function clearPairing(cancel = true) {
    const code = currentPairingCode;
    currentPairingCode = '';
    currentPairingEndpoint = '';
    clearInterval(pairingTimer);
    pairingTimer = null;
    manualPairing.open = false;
    renderManualPairing();
    pairCode.replaceChildren();
    pairCode.setAttribute('aria-busy', 'false');
    if (cancel && code && invoke) invoke('cancel_pairing', { code }).catch(() => {});
  }
  function updatePairingCountdown() {
    if (!currentPairingCode) return;
    const remaining = Math.max(0, Math.ceil((pairingExpiresAt - Date.now()) / 1000));
    if (!remaining) {
      clearPairing();
      pairAddress.textContent = 'Code expired. Generate a new one.';
      pairCode.textContent = 'QR code expired';
      return;
    }
    pairAddress.textContent = `Expires in ${Math.floor(remaining / 60)}:${String(remaining % 60).padStart(2, '0')}`;
  }

  async function openPairingDialog() {
    if (!invoke) return notify('Pairing is available in the installed Windows companion.');
    if (pairingLoading) return;
    if (!pairDialog.open) pairDialog.showModal();
    hideHostAddress();
    clearPairing();
    const request = ++pairingRequest;
    pairingLoading = true;
    refreshPairing.disabled = true;
    pairCode.setAttribute('aria-busy', 'true');
    pairCode.textContent = 'Preparing QR code...';
    pairAddress.textContent = 'Preparing code...';
    try {
      const pairing = await invoke('start_pairing');
      if (request !== pairingRequest || !pairDialog.open) {
        invoke('cancel_pairing', { code: pairing.code }).catch(() => {});
        return;
      }
      currentPairingCode = pairing.code;
      currentPairingEndpoint = `${pairing.address}:${pairing.port}`;
      pairingExpiresAt = Date.now() + pairing.expiresInSeconds * 1000;
      const width = pairing.qrWidth;
      const logoStart = (width - 9) / 2;
      let path = '';
      pairing.qrModules.forEach((dark, index) => {
        const x = index % width, y = Math.floor(index / width);
        if (pairing.qrLogo && x >= logoStart && x < logoStart + 9 && y >= logoStart && y < logoStart + 9) return;
        if (dark) path += `M${x} ${y}h1v1h-1z`;
      });
      const logo = pairing.qrLogo
        ? `<svg x="${logoStart + 1}" y="${logoStart + 1}" width="7" height="7" viewBox="0 0 64 64" shape-rendering="geometricPrecision"><path fill="#291b40" d="M43 11h8l-7 9H25c-7 0-11 4-11 12s4 12 11 12h19l7 9H25C12 53 5 45 5 32s7-21 20-21h18Z"/><path fill="#7652bd" d="M29 22v20l17-10-17-10Z"/></svg>` : '';
      pairCode.innerHTML = `<svg viewBox="-4 -4 ${width + 8} ${width + 8}" role="img" aria-label="Scan to pair your phone"><rect x="-4" y="-4" width="${width + 8}" height="${width + 8}" fill="#fff"/><path fill="#291b40" d="${path}"/>${logo}</svg>`;
      pairCode.setAttribute('aria-busy', 'false');
      renderManualPairing();
      updatePairingCountdown();
      pairingTimer = setInterval(updatePairingCountdown, 1000);
      refresh();
    } catch {
      if (request !== pairingRequest) return;
      pairCode.setAttribute('aria-busy', 'false');
      pairCode.textContent = 'Could not create a QR code.';
      pairAddress.textContent = 'Try generating a new code.';
    } finally {
      pairingLoading = false;
      refreshPairing.disabled = false;
    }
  }

  document.querySelector('.pair-button').addEventListener('click', openPairingDialog);
  refreshPairing.addEventListener('click', openPairingDialog);
  function closePairingDialog() {
    pairingRequest++;
    clearPairing();
    if (pairDialog.open) pairDialog.close();
  }
  document.getElementById('close-pairing').addEventListener('click', closePairingDialog);
  pairDialog.addEventListener('cancel', event => {
    event.preventDefault();
    closePairingDialog();
  });
  pairDialog.addEventListener('close', () => {
    if (!pairDialog.open && currentPairingCode) closePairingDialog();
  });
  manualPairing.addEventListener('toggle', renderManualPairing);
  async function copyPairingValue(value, label) {
    if (!manualPairing.open || !currentPairingCode || Date.now() >= pairingExpiresAt) return;
    try {
      await navigator.clipboard.writeText(value);
      notify(label + ' copied.');
    } catch { notify('Select and copy the value manually.'); }
  }
  document.getElementById('copy-code').addEventListener('click', () => copyPairingValue(currentPairingCode, 'Pairing code'));
  document.getElementById('copy-address').addEventListener('click', () => copyPairingValue(currentPairingEndpoint, 'PC address'));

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

  let lastUpdateCheckAt = 0;
  updateCheckBtn.addEventListener('click', async () => {
    if (updateBusy || Date.now() - lastUpdateCheckAt < 2500) return;
    if (!invoke) return notify('Update checks run inside the installed desktop app.');
    updateBusy = true;
    lastUpdateCheckAt = Date.now();
    updateCheckBtn.disabled = true;
    updateCheckBtn.textContent = 'Checking…';
    renderUpdateState('Checking GitHub Releases…');
    try {
      const result = await invoke('check_for_updates', {
        install: Boolean(settingsState.autoUpdate),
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
      updateCheckBtn.disabled = false;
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
