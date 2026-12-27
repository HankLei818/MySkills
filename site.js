'use strict';

const params = new URLSearchParams(location.search);
const zh = params.get('lang') === 'zh';
const short = params.get('cut') === 'short';
const cut = document.querySelector('#cut');
const captions = document.querySelector('#captions');
const language = document.querySelector('#lang');
const movie = document.querySelector('#movie');
const play = document.querySelector('#play');
const cover = document.querySelector('#cover');
const videoError = document.querySelector('#video-error');
const format = short ? 'short' : 'demo';
const uiLang = zh ? 'zh' : 'en';
const videoName = 'MySkills-' + format + '-' + uiLang + '.mp4';

if (zh) {
  document.documentElement.lang = 'zh-Hans';
  document.title = 'MySkills · 你的 Agent 真的加载了这个技能吗？';
  document.querySelector('meta[name=description]').content =
    '在本机逐轮查看编程助手的提问、技能请求、失败、重试和回答。MySkills 是适用于 macOS、Windows 和 Linux 的开源桌面应用。';
  document.querySelector('link[rel=canonical]').href += '?lang=zh';
  for (const item of document.querySelectorAll('[data-zh]')) item.textContent = item.dataset.zh;
  for (const item of document.querySelectorAll('[data-label]')) item.setAttribute('aria-label', item.dataset.label);
  for (const item of document.querySelectorAll('[data-alt]')) item.alt = item.dataset.alt;
  for (const name of ['replay', 'failure', 'retry', 'chart']) {
    const filename = name + '.png';
    for (const image of document.querySelectorAll('img[src="' + filename + '"]')) image.src = name + '-zh.png';
    for (const link of document.querySelectorAll('a[href="' + filename + '"]')) link.href = name + '-zh.png';
  }
  document.querySelector('.guide').href = 'https://github.com/HankLei818/MySkills/blob/main/README.zh-CN.md#不接入个人日志先试一次复盘';
  language.lang = language.hreflang = 'en';
}

if (short) {
  document.querySelector('.cinema').classList.add('portrait');
  movie.width = 1080;
  movie.height = 1920;
  cut.querySelector('span').textContent = zh ? '看横版 · 36 秒' : 'Wide · 36s';
}
movie.src = videoName;
for (const item of document.querySelectorAll('[data-video]')) item.href = videoName;
document.querySelector('#fallback').href = 'https://github.com/HankLei818/MySkills/releases/download/v1.0.5/' + videoName;
for (const option of captions.options) {
  if (!option.value) continue;
  const track = document.createElement('track');
  track.kind = 'subtitles';
  track.label = option.textContent;
  track.srclang = option.value;
  track.src = format + '-' + option.value + '.vtt';
  movie.append(track);
}
function url(chinese, vertical, hash) {
  const query = new URLSearchParams();
  if (chinese) query.set('lang', 'zh');
  if (vertical) query.set('cut', 'short');
  if (captions.value || explicitOff) query.set('cc', captions.value || 'off');
  return (query.toString() ? '?' + query : './') + hash;
}
function updateLanguageLink() {
  language.href = url(!zh, short, location.hash);
  cut.href = url(zh, !short, '#watch');
}
const captionLine = document.querySelector('#caption-line');
const requested = params.get('cc');
let explicitOff = requested === 'off';
if ([...captions.options].some(option => option.value === requested)) captions.value = requested;
function fullscreen() {
  return Boolean(document.fullscreenElement || movie.webkitDisplayingFullscreen);
}
function paintCue() {
  const track = [...movie.textTracks].find(t => t.mode === 'hidden');
  captionLine.hidden = !track || !cover.hidden || fullscreen();
  captionLine.lang = track?.language || document.documentElement.lang;
  captionLine.textContent = track?.activeCues?.[0]?.text || '';
}
function showSubtitles() {
  // Keep captions below the screen so the log and the receipt stay legible.
  // In native fullscreen, hand the selected WebVTT track back to the player.
  const mode = fullscreen() ? 'showing' : 'hidden';
  for (const track of movie.textTracks) {
    const target = track.language === captions.value ? mode : 'disabled';
    if (track.mode !== target) track.mode = target;
  }
  paintCue();
  updateLanguageLink();
}
function selectTrack() {
  explicitOff = !captions.value;
  showSubtitles();
  history.replaceState(null, '', url(zh, short, location.hash));
}
for (const track of movie.textTracks) track.addEventListener('cuechange', paintCue);
captions.addEventListener('change', selectTrack);
document.addEventListener('fullscreenchange', showSubtitles);
movie.addEventListener('webkitbeginfullscreen', showSubtitles);
movie.addEventListener('webkitendfullscreen', showSubtitles);
movie.addEventListener('playing', paintCue);
let loadingTracks = true;
movie.addEventListener('loadedmetadata', () => {
  showSubtitles();
  loadingTracks = false;
}, { once: true });
movie.textTracks.addEventListener('change', () => {
  if (loadingTracks) {
    showSubtitles();
    return;
  }
  const native = [...movie.textTracks].find(t => t.mode === 'showing');
  if (native && native.language !== captions.value) {
    captions.value = native.language;
    selectTrack();
  } else if (fullscreen() && !native && captions.value) {
    captions.value = '';
    selectTrack();
  }
});
captions.hidden = cut.hidden = false;
cover.hidden = false;
showSubtitles();
window.addEventListener('hashchange', updateLanguageLink);
// The native replay doubles as the poster until the local video artwork has loaded.
movie.controls = false;
const poster = new Image();
poster.onload = () => {
  movie.poster = poster.src;
  cover.querySelector('img').src = poster.src;
};
poster.src = (short ? 'short-' : 'poster-') + uiLang + '.jpg';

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
  paintCue();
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
  paintCue();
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
  const cinema = document.querySelector('.cinema');
  const bounds = cinema.getBoundingClientRect();
  if (bounds.top < 0 || bounds.bottom > window.innerHeight) cinema.scrollIntoView({ block: 'center' });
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
