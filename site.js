'use strict';

const zh = new URLSearchParams(location.search).get('lang') === 'zh';
const language = document.querySelector('#lang');
const movie = document.querySelector('#movie');
const play = document.querySelector('#play');
const cover = document.querySelector('#cover');
const videoError = document.querySelector('#video-error');
const videoName = zh ? 'MySkills-demo-zh.mp4' : 'MySkills-demo-en.mp4';

if (zh) {
  document.documentElement.lang = 'zh-Hans';
  document.title = 'MySkills · 你的 Agent 真的加载了这个技能吗？';
  document.querySelector('meta[name=description]').content =
    '在本机逐轮查看编程助手的提问、技能请求、失败、重试和回答。MySkills 是适用于 macOS、Windows 和 Linux 的开源桌面应用。';
  document.querySelector('link[rel=canonical]').href += '?lang=zh';
  for (const item of document.querySelectorAll('[data-zh]')) item.textContent = item.dataset.zh;
  for (const item of document.querySelectorAll('[data-label]')) item.setAttribute('aria-label', item.dataset.label);
  for (const item of document.querySelectorAll('[data-alt]')) item.alt = item.dataset.alt;
  for (const item of document.querySelectorAll('[data-video]')) item.href = videoName;
  for (const name of ['replay', 'failure', 'retry', 'chart']) {
    const filename = name + '.png';
    for (const image of document.querySelectorAll('img[src="' + filename + '"]')) image.src = name + '-zh.png';
    for (const link of document.querySelectorAll('a[href="' + filename + '"]')) link.href = name + '-zh.png';
  }
  document.querySelector('.guide').href = 'https://github.com/HankLei818/MySkills/blob/main/README.zh-CN.md#不接入个人日志先试一次复盘';
  language.lang = language.hreflang = 'en';
  movie.src = videoName;
  document.querySelector('#fallback').href = 'https://github.com/HankLei818/MySkills/releases/download/v1.0.3/' + videoName;
}

function updateLanguageLink() {
  language.href = (zh ? './' : '?lang=zh') + location.hash;
}
updateLanguageLink();
window.addEventListener('hashchange', updateLanguageLink);

// The native replay doubles as the poster until the local video artwork has loaded.
cover.hidden = false;
movie.controls = false;
const poster = new Image();
poster.onload = () => {
  movie.poster = poster.src;
  cover.querySelector('img').src = poster.src;
};
poster.src = zh ? 'poster-zh.jpg' : 'poster-en.jpg';

function updateButton() {
  const playing = !movie.paused && !movie.ended;
  const label = playing ? (zh ? '暂停演示' : 'Pause demo')
    : (movie.currentTime > 0 && !movie.ended) ? (zh ? '继续观看' : 'Resume demo')
    : (zh ? '观看演示' : 'Watch demo');
  play.classList.toggle('active', playing);
  play.querySelector('span').textContent = label;
}
function showFallback() {
  videoError.hidden = false;
  movie.controls = false;
  cover.hidden = false;
  updateButton();
}
for (const signal of ['playing', 'pause', 'ended']) movie.addEventListener(signal, updateButton);
movie.addEventListener('error', showFallback);
movie.addEventListener('playing', () => { videoError.hidden = true; });
function toggleVideo(event) {
  event.preventDefault();
  if (!movie.paused) {
    movie.pause();
    return;
  }
  const focusPlayer = document.activeElement === cover;
  cover.hidden = true;
  movie.controls = true;
  if (focusPlayer) movie.focus({ preventScroll: true });
  if (movie.error) movie.load();
  movie.play().catch(error => {
    if (error.name !== 'AbortError') showFallback();
  });
  if (location.hash !== '#watch') {
    history.replaceState(null, '', '#watch');
    updateLanguageLink();
  }
  const bounds = movie.getBoundingClientRect();
  if (bounds.top < 0 || bounds.bottom > window.innerHeight) movie.scrollIntoView({ block: 'center' });
}
play.addEventListener('click', toggleVideo);
cover.addEventListener('click', toggleVideo);

const tabList = document.querySelector('[role=tablist]');
const tabs = [...tabList.querySelectorAll('[role=tab]')];
const mobile = matchMedia('(max-width: 860px)');
function updateOrientation() {
  tabList.setAttribute('aria-orientation', mobile.matches ? 'horizontal' : 'vertical');
}
updateOrientation();
mobile.addEventListener('change', updateOrientation);
function choose(next) {
  for (const tab of tabs) {
    const current = tab === next;
    tab.setAttribute('aria-selected', String(current));
    tab.tabIndex = current ? 0 : -1;
    document.getElementById(tab.getAttribute('aria-controls')).hidden = !current;
  }
}
for (const tab of tabs) {
  tab.addEventListener('click', () => choose(tab));
  tab.addEventListener('keydown', event => {
    const i = tabs.indexOf(tab);
    const last = tabs.length - 1;
    const destinations = {
      ArrowLeft: i === 0 ? last : i - 1, ArrowRight: i === last ? 0 : i + 1,
      Home: 0, End: last
    };
    if (!mobile.matches) {
      destinations.ArrowUp = destinations.ArrowLeft;
      destinations.ArrowDown = destinations.ArrowRight;
    }
    if (!Object.hasOwn(destinations, event.key) || event.altKey || event.ctrlKey || event.metaKey) return;
    event.preventDefault();
    const next = tabs[destinations[event.key]];
    choose(next);
    next.focus();
  });
}
