import Lenis from 'lenis';
import { animate, inView, scroll, stagger } from 'motion';

const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
const coarse = window.matchMedia('(pointer: coarse)');
const isMobile = () => coarse.matches || window.innerWidth <= 900;

const year = document.getElementById('copyright-year');
function updateCopyright(): void {
  if (!year) return;
  const current = new Date().getFullYear();
  year.textContent = current <= 2026 ? '2026' : `2026-${current < 2100 ? String(current).slice(-2) : current}`;
  year.setAttribute('datetime', String(current));
}
updateCopyright();

const progress = document.querySelector<HTMLElement>('.progress');
let maxScroll = 0;
let progressRaf = 0;

const measureScroll = () => {
  maxScroll = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
};

const renderProgress = () => {
  progressRaf = 0;
  if (!progress) return;
  const ratio = maxScroll > 0 ? Math.max(0, Math.min(1, window.scrollY / maxScroll)) : 0;
  progress.style.transform = `scaleX(${ratio})`;
};

const scheduleProgress = () => {
  if (!progressRaf) {
    progressRaf = requestAnimationFrame(renderProgress);
  }
};

measureScroll();
renderProgress();
if ('ResizeObserver' in window) {
  new ResizeObserver(() => {
    measureScroll();
    scheduleProgress();
  }).observe(document.documentElement);
}
window.addEventListener('resize', () => {
  measureScroll();
  scheduleProgress();
}, { passive: true });
window.addEventListener('scroll', scheduleProgress, { passive: true });

let lenis: Lenis | null = null;
let lenisFrame = 0;

const stopLenisLoop = () => {
  if (lenisFrame) {
    cancelAnimationFrame(lenisFrame);
    lenisFrame = 0;
  }
};

const startLenisLoop = () => {
  if (!lenis || lenisFrame || document.hidden) return;
  const raf = (time: number) => {
    if (!lenis || document.hidden) {
      lenisFrame = 0;
      return;
    }
    lenis.raf(time);
    lenisFrame = requestAnimationFrame(raf);
  };
  lenisFrame = requestAnimationFrame(raf);
};

document.addEventListener('visibilitychange', () => {
  document.documentElement.dataset.hidden = document.hidden ? 'true' : 'false';
  if (!document.hidden) {
    updateCopyright();
    startLenisLoop();
  } else {
    stopLenisLoop();
  }
});

if (!reduced.matches) {
  const mobile = isMobile();
  if (!mobile) {
    lenis = new Lenis({ duration: 1.1, smoothWheel: true, anchors: { offset: -75 } });
    startLenisLoop();
    window.addEventListener('pagehide', (event) => {
      if (!event.persisted) {
        stopLenisLoop();
        lenis?.destroy();
        lenis = null;
      }
    });
  }

  const ease = [0.22, 1, 0.36, 1] as const;
  const heroDist = mobile ? 18 : 32;
  const revealDist = mobile ? 20 : 48;
  const revealDur = mobile ? 0.55 : 0.85;

  animate('.hero-copy > *', { opacity: [0, 1], y: [heroDist, 0] }, { duration: mobile ? 0.55 : 0.85, delay: stagger(mobile ? 0.06 : 0.09), ease });
  animate('.phone', { opacity: [0, 1], scale: [0.92, 1], rotate: [-18, -12] }, { duration: mobile ? 0.75 : 1.2, delay: 0.1, ease });

  if (!mobile) {
    animate('.orbit-a', { rotate: [0, 360] }, { duration: 70, repeat: Infinity, ease: 'linear' });
    const art = document.querySelector<HTMLElement>('.hero-art');
    const hero = document.querySelector<HTMLElement>('.hero');
    if (art && hero) {
      scroll((value) => { art.style.transform = `translateY(${value * 65}px)`; }, { target: hero, offset: ['start start', 'end start'] });
    }
  }

  inView('.reveal', (element) => {
    animate(element, { opacity: [0, 1], y: [revealDist, 0] }, { duration: revealDur, ease });
  }, { amount: 0.08 });

  const line = document.querySelector<HTMLElement>('.story-line span');
  const story = document.querySelector<HTMLElement>('.story-steps');
  if (line && story) {
    scroll((value) => { line.style.transform = `scaleY(${value})`; }, { target: story, offset: ['start 0.8', 'end 0.6'] });
  }
}

interface GitHubAsset {
  name?: string;
  browser_download_url?: string;
}

const RELEASE_REPO = 'kuberbassi/controlon';
const RELEASE_FALLBACK = `https://github.com/${RELEASE_REPO}/releases/latest`;

function trustedReleaseAssetUrl(asset: GitHubAsset | undefined): string {
  if (!asset || typeof asset.browser_download_url !== 'string') return '';
  try {
    const url = new URL(asset.browser_download_url);
    return url.origin === 'https://github.com' &&
      url.pathname.startsWith(`/${RELEASE_REPO}/releases/download/`)
      ? url.href
      : '';
  } catch {
    return '';
  }
}

function pickReleaseAsset(assets: GitHubAsset[], patterns: RegExp[]): string {
  for (const pattern of patterns) {
    const match = assets.find((asset) => pattern.test(asset.name || '') && trustedReleaseAssetUrl(asset));
    if (match) return trustedReleaseAssetUrl(match);
  }
  return '';
}

function loadLatestRelease(): void {
  const winBtn = document.getElementById('dl-windows') as HTMLAnchorElement | null;
  const androidBtn = document.getElementById('dl-android') as HTMLAnchorElement | null;
  if (!winBtn && !androidBtn) return;

  fetch(`https://api.github.com/repos/${RELEASE_REPO}/releases/latest`, {
    headers: { Accept: 'application/vnd.github+json' },
  })
    .then((res) => (res.ok ? res.json() : null))
    .then((data) => {
      if (!data || !Array.isArray(data.assets)) return;
      const assets = data.assets as GitHubAsset[];
      const releaseUrl =
        typeof data.html_url === 'string' && data.html_url.startsWith(`https://github.com/${RELEASE_REPO}/releases/`)
          ? data.html_url
          : RELEASE_FALLBACK;
      const winUrl = pickReleaseAsset(assets, [/-windows-x64-setup\.exe$/i, /[_-]x64-setup\.exe$/i]);
      const androidUrl = pickReleaseAsset(assets, [/-android-universal\.apk$/i, /-android.*\.apk$/i]);
      if (winBtn) winBtn.href = winUrl || releaseUrl;
      if (androidBtn) androidBtn.href = androidUrl || releaseUrl;
    })
    .catch(() => {});
}

loadLatestRelease();
