import Lenis from 'lenis';
import { animate, inView, scroll, stagger } from 'motion';

const reduced = window.matchMedia('(prefers-reduced-motion: reduce)');
const year = document.getElementById('copyright-year');
function updateCopyright(): void {
  if (!year) return;
  const current = new Date().getFullYear();
  year.textContent = current <= 2026 ? '2026' : `2026-${current < 2100 ? String(current).slice(-2) : current}`;
  year.setAttribute('datetime', String(current));
}
updateCopyright();
document.addEventListener('visibilitychange', updateCopyright);
window.setInterval(updateCopyright, 60 * 60 * 1000);
const progress = document.querySelector<HTMLElement>('.progress');
const updateProgress = () => {
  if (!progress) return;
  const length = document.documentElement.scrollHeight - innerHeight;
  progress.style.transform = `scaleX(${length > 0 ? Math.max(0, Math.min(1, scrollY / length)) : 0})`;
};
window.addEventListener('scroll', updateProgress, { passive: true });
window.addEventListener('resize', updateProgress, { passive: true });
updateProgress();
if (!reduced.matches) {
  const lenis = new Lenis({ duration: 1.1, smoothWheel: true, anchors: { offset: -75 } });
  let frame = 0;
  const raf = (time: number) => { lenis.raf(time); frame = requestAnimationFrame(raf); };
  frame = requestAnimationFrame(raf);
  window.addEventListener('pagehide', (event) => { if (!event.persisted) { cancelAnimationFrame(frame); lenis.destroy(); } });
  const ease = [0.22, 1, 0.36, 1] as const;
  animate('.hero-copy > *', { opacity: [0, 1], y: [32, 0] }, { duration: .85, delay: stagger(.09), ease });
  animate('.phone', { opacity: [0, 1], scale: [.88, 1], rotate: [-20, -12] }, { duration: 1.2, delay: .15, ease });
  animate('.float-label', { opacity: [0, 1], y: [20, 0] }, { duration: .8, delay: stagger(.15, { startDelay: .5 }), ease });
  animate('.orbit-a', { rotate: [0, 360] }, { duration: 70, repeat: Infinity, ease: 'linear' });
  animate('.float-label', { y: [0, -9, 0] }, { duration: 4, delay: 1.4, repeat: Infinity, ease: 'easeInOut' });
  inView('.reveal', element => { animate(element, { opacity: [0, 1], y: [48, 0] }, { duration: .85, ease }); }, { amount: .1 });
  const line = document.querySelector<HTMLElement>('.story-line span');
  const story = document.querySelector<HTMLElement>('.story-steps');
  if (line && story) scroll((value) => { line.style.transform = `scaleY(${value})`; }, { target: story, offset: ['start 0.8', 'end 0.6'] });
  const art = document.querySelector<HTMLElement>('.hero-art');
  const hero = document.querySelector<HTMLElement>('.hero');
  if (art && hero) scroll((value) => { art.style.transform = `translateY(${value * 65}px)`; }, { target: hero, offset: ['start start', 'end start'] });
}
fetch('https://api.github.com/repos/kuberbassi/controlon/releases/latest', { headers: { Accept: 'application/vnd.github+json' } })
  .then(response => { if (!response.ok) throw new Error('Release unavailable'); return response.json(); })
  .then((release: { assets: { name: string; browser_download_url: string }[] }) => {
    for (const [id, suffix] of [['dl-windows', '.exe'], ['dl-android', '.apk']]) {
      const link = document.getElementById(id) as HTMLAnchorElement | null;
      const asset = release.assets.find(item => item.name.endsWith(suffix));
      if (link && asset) link.href = asset.browser_download_url;
    }
  }).catch(() => {});
