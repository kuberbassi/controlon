import Lenis from 'lenis';
import { animate, inView, scroll, stagger } from 'motion';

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
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  if (reducedMotion.matches) return;

  document.documentElement.classList.add('motion-ready');
  const ease = [0.22, 1, 0.36, 1] as const;

  animate('.topbar', { opacity: [0, 1], y: [-12, 0] }, { duration: 0.65, ease });
  animate(
    '.hero-copy > *',
    { opacity: [0, 1], y: [20, 0] },
    { duration: 0.72, delay: stagger(0.075), ease },
  );
  animate(
    '.hero-visual',
    { opacity: [0, 1], y: [20, 0], scale: [0.975, 1] },
    { duration: 0.9, delay: 0.16, ease },
  );

  const revealTargets = document.querySelectorAll<HTMLElement>(
    '.section-heading, .architecture, .step, .closing',
  );
  revealTargets.forEach((element) => element.classList.add('motion-reveal'));
  inView(
    '.motion-reveal',
    (element) => {
      animate(element, { opacity: [0, 1], y: [22, 0] }, { duration: 0.68, ease });
    },
    { amount: 0.12 },
  );

  const flowNodes = Array.from(document.querySelectorAll<HTMLElement>('.flow-node'));
  if (flowNodes.length) {
    inView(
      '.architecture',
      () => {
        animate(
          flowNodes,
          { opacity: [0.45, 1], y: [14, 0] },
          { duration: 0.62, delay: stagger(0.085), ease },
        );
      },
      { amount: 0.18 },
    );
  }

  const featureCards = Array.from(document.querySelectorAll<HTMLElement>('.feature'));
  if (featureCards.length) {
    inView(
      '.feature-grid',
      () => {
        animate(
          featureCards,
          { opacity: [0, 1], y: [18, 0] },
          { duration: 0.55, delay: stagger(0.075), ease },
        );
      },
      { amount: 0.12 },
    );
  }
}

function initializeSmoothScroll(): void {
  const progress = document.querySelector<HTMLElement>('.scroll-progress');
  const updateProgress = (): void => {
    if (!progress) return;
    const scrollable = document.documentElement.scrollHeight - window.innerHeight;
    const amount = scrollable > 0 ? window.scrollY / scrollable : 0;
    progress.style.transform = `scaleX(${Math.max(0, Math.min(1, amount))})`;
  };
  window.addEventListener('scroll', updateProgress, { passive: true });
  window.addEventListener('resize', updateProgress, { passive: true });
  updateProgress();

  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  const lenis = new Lenis({ duration: 1.05, smoothWheel: true, anchors: true });
  let frame = 0;
  const raf = (time: number): void => {
    lenis.raf(time);
    frame = window.requestAnimationFrame(raf);
  };
  frame = window.requestAnimationFrame(raf);
  lenis.on('scroll', updateProgress);

  window.addEventListener(
    'pagehide',
    () => {
      window.cancelAnimationFrame(frame);
      lenis.destroy();
    },
    { once: true },
  );
}

function initializeScrollStory(): void {
  if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
  const section = document.querySelector<HTMLElement>('.architecture');
  const fill = document.querySelector<HTMLElement>('.flow-track-fill');
  if (!section || !fill) return;

  scroll(
    (_progress, { y }) => {
      fill.style.transform = `scaleX(${y.progress})`;
    },
    { target: section, offset: ['start end', 'end start'] },
  );
}

function initializeNavigation(): void {
  const topbar = document.querySelector<HTMLElement>('.topbar');
  const toggle = document.querySelector<HTMLButtonElement>('.nav-toggle');
  const nav = document.getElementById('main-nav');
  if (!topbar || !toggle || !nav) return;

  const close = (): void => {
    topbar.classList.remove('nav-open');
    toggle.setAttribute('aria-expanded', 'false');
    toggle.setAttribute('aria-label', 'Open navigation');
  };
  toggle.addEventListener('click', () => {
    const isOpen = toggle.getAttribute('aria-expanded') === 'true';
    if (isOpen) {
      close();
      return;
    }

    topbar.classList.add('nav-open');
    toggle.setAttribute('aria-expanded', 'true');
    toggle.setAttribute('aria-label', 'Close navigation');
    if (!window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      animate(nav, { opacity: [0, 1], y: [-8, 0], scale: [0.98, 1] }, { duration: 0.22 });
    }
  });

  nav.querySelectorAll('a[href^="#"]').forEach((link) => link.addEventListener('click', close));
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape') close();
  });
  document.addEventListener('click', (event) => {
    if (!topbar.contains(event.target as Node)) close();
  });

  window.matchMedia('(min-width: 621px)').addEventListener('change', close);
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
  initializeSmoothScroll();
  initializeMotion();
  initializeScrollStory();
  initializeNavigation();
  void hydrateDownloads();
});
