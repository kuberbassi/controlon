interface ReleaseAsset {
  name: string;
  browser_download_url: string;
  size: number;
}

interface GitHubRelease {
  tag_name: string;
  html_url: string;
  assets: ReleaseAsset[];
}

const REPO = 'kuberbassi/controlon';
const API_URL = `https://api.github.com/repos/${REPO}/releases/latest`;
const FALLBACK_URL = `https://github.com/${REPO}/releases/latest`;
const VIGEMBUS_DOWNLOAD_URL =
  'https://github.com/nefarius/ViGEmBus/releases/download/v1.22.0/ViGEmBus_1.22.0_x64_x86_arm64.exe';

function startDownload(url: string): void {
  const link = document.createElement('a');
  link.href = url;
  link.tabIndex = -1;
  link.setAttribute('aria-hidden', 'true');
  link.style.position = 'fixed';
  link.style.left = '-9999px';
  document.body.appendChild(link);
  link.click();
  link.remove();
}

function handleWindowsDownload(event: MouseEvent): void {
  const button = event.currentTarget;
  if (!(button instanceof HTMLAnchorElement)) return;

  const installerUrl = button.href;

  if (installerUrl !== FALLBACK_URL) {
    event.preventDefault();
    startDownload(installerUrl);
  }
  startDownload(VIGEMBUS_DOWNLOAD_URL);
}

function updateCopyrightYear(): void {
  const year = document.getElementById('copyright-year');
  if (!year) return;

  const currentYear = String(new Date().getFullYear());
  year.textContent = currentYear;
  year.setAttribute('datetime', currentYear);
}

function formatBytes(bytes: number): string {
  if (!bytes) return '';
  const mb = bytes / (1024 * 1024);
  return `${mb.toFixed(1)} MB`;
}

async function hydrateDownloads(): Promise<void> {
  const winBtn = document.getElementById('dl-windows') as HTMLAnchorElement | null;
  const apkBtn = document.getElementById('dl-android') as HTMLAnchorElement | null;
  const winMeta = document.getElementById('dl-windows-meta');
  const apkMeta = document.getElementById('dl-android-meta');
  const versionBadge = document.getElementById('release-version');

  try {
    const res = await fetch(API_URL, {
      headers: { Accept: 'application/vnd.github+json' },
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const release = (await res.json()) as GitHubRelease;

    if (versionBadge && release.tag_name) {
      versionBadge.textContent = release.tag_name;
    }

    const exe = release.assets.find((a) => a.name.endsWith('.exe'));
    const apk = release.assets.find((a) => a.name.endsWith('.apk'));

    if (winBtn && exe) {
      winBtn.href = exe.browser_download_url;
      winBtn.removeAttribute('target');
      if (winMeta) winMeta.textContent = `Windows 10/11 x64 · ${formatBytes(exe.size)}`;
    }
    if (apkBtn && apk) {
      apkBtn.href = apk.browser_download_url;
      if (apkMeta) apkMeta.textContent = `Android 9.0+ · ${formatBytes(apk.size)}`;
    }
  } catch (error) {
    console.warn('Could not load the latest ControlON release:', error);
    if (winBtn) winBtn.href = FALLBACK_URL;
    if (apkBtn) apkBtn.href = FALLBACK_URL;
    if (versionBadge) versionBadge.textContent = 'See latest release';
    if (winMeta) winMeta.textContent = 'Windows 10/11 x64';
    if (apkMeta) apkMeta.textContent = 'Android 9.0+';
  }
}

document.addEventListener('DOMContentLoaded', () => {
  const windowsButton = document.getElementById('dl-windows');
  windowsButton?.addEventListener('click', handleWindowsDownload);
  updateCopyrightYear();
  void hydrateDownloads();
});
