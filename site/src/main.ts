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

function updateCopyrightYear(): void {
  const year = document.getElementById('copyright-year');
  if (!year) return;

  const currentYear = String(new Date().getFullYear());
  year.textContent = currentYear;
  year.setAttribute('datetime', currentYear);
}

function initializeMotion(): void {
  const revealItems = Array.from(
    document.querySelectorAll<HTMLElement>(
      '.section-heading, .architecture, .feature, .step, .closing',
    ),
  );

  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  revealItems.forEach((element, index) => {
    element.classList.add('reveal');
    const stagger = element.matches('.feature, .step') ? (index % 4) * 65 : 0;
    element.style.setProperty('--reveal-delay', `${stagger}ms`);
  });

  if (!("IntersectionObserver" in window)) {
    revealItems.forEach((element) => element.classList.add('is-visible'));
    return;
  }

  document.documentElement.classList.add('motion-ready');
  const observer = new IntersectionObserver(
    (entries) => {
      entries.forEach((entry) => {
        if (!entry.isIntersecting) return;
        entry.target.classList.add('is-visible');
        observer.unobserve(entry.target);
      });
    },
    { rootMargin: '0px 0px -8% 0px', threshold: 0.08 },
  );
  revealItems.forEach((element) => observer.observe(element));
}

function initializeScrollProgress(): void {
  const progress = document.querySelector<HTMLElement>('.scroll-progress');
  if (!progress) return;

  let scheduled = false;
  const update = (): void => {
    scheduled = false;
    const scrollable = document.documentElement.scrollHeight - window.innerHeight;
    const amount = scrollable > 0 ? window.scrollY / scrollable : 0;
    progress.style.transform = `scaleX(${Math.max(0, Math.min(1, amount))})`;
  };

  window.addEventListener(
    'scroll',
    () => {
      if (scheduled) return;
      scheduled = true;
      window.requestAnimationFrame(update);
    },
    { passive: true },
  );
  window.addEventListener('resize', update, { passive: true });
  update();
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
  updateCopyrightYear();
  initializeMotion();
  initializeScrollProgress();
  void hydrateDownloads();
});
