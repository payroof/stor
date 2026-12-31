// The player of a video or a recording, in the colours of the store. The browser plays, and
// everything pressed is here: one look in every browser, and the same keys.
import { icon, node, safeURL, setIconLabel } from "./ui.js";

const STEP = 5;
const RATES = [1, 1.25, 1.5, 2];
// The controls of a playing video leave after this long without a move.
const IDLE = 2500;

/** Seconds as "3:07" or "1:02:07". */
export function clockLabel(seconds) {
  if (!Number.isFinite(seconds) || seconds < 0) return "–:––";
  const whole = Math.floor(seconds);
  const two = (value) => String(value).padStart(2, "0");
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  return hours ? `${hours}:${two(minutes)}:${two(whole % 60)}` : `${minutes}:${two(whole % 60)}`;
}
/** Where a step leads, within the recording. */
export const stepTo = (at, by, length) => Math.max(0, Math.min(Number.isFinite(length) ? length : 0, at + by));
/** The speed after this one. */
export const nextRate = (rate) => RATES[(RATES.indexOf(rate) + 1) % RATES.length];

function control(label, symbol, className, press) {
  const button = node("button", null, `icon-button ${className}`);
  button.type = "button";
  setIconLabel(button, label, symbol);
  button.addEventListener("click", press);
  return button;
}
function slider(label, className) {
  const range = node("input", null, className);
  range.type = "range";
  range.min = "0";
  range.step = "any";
  range.setAttribute("aria-label", label);
  return range;
}
const fill = (range, name, share) => range.style.setProperty(name, `${Math.max(0, Math.min(1, share || 0)) * 100}%`);

/** `poster` is the address of a picture, `tag` what this is beside the whole ("Trailer"). */
export function player(media, { title = String(media.name || ""), poster = "", tag = "", preload = "metadata" } = {}) {
  const video = media.type === "video";
  const url = safeURL(media.url);
  const frame = node("div", null, `player ${media.type}`);
  frame.setAttribute("role", "group");
  frame.setAttribute("aria-label", [tag, title || (video ? "Video" : "Audio")].filter(Boolean).join(": "));
  const source = node(media.type);
  source.preload = preload;
  if (video) {
    source.setAttribute("playsinline", "");
    if (poster) source.poster = poster;
  }

  const press = () => {
    // A refusal is told by the `error` event, or was asked for by a pause.
    if (source.paused) source.play().catch(() => {});
    else source.pause();
  };
  const seek = (to) => {
    source.currentTime = to;
    showTime();
  };
  const play = control("Play", "start", "player-play", press);
  const line = slider("Position", "player-line");
  line.max = "0";
  line.value = "0";
  line.disabled = true;
  const time = node("span", null, "player-time");
  const rate = node("button", "1×", "player-rate");
  rate.type = "button";
  const sound = control("Mute", "volume", "player-sound", () => (source.muted = !source.muted));
  const loudness = slider("Volume", "player-volume");
  loudness.max = "1";
  loudness.value = "1";
  const bar = node("div", null, "player-bar");
  bar.append(play, line, time, rate, sound, loudness);

  let dragging = false;
  function showTime() {
    const { currentTime: at, duration } = source;
    if (!dragging) line.value = String(at);
    fill(line, "--at", at / duration);
    time.textContent = `${clockLabel(at)} / ${clockLabel(duration)}`;
    line.setAttribute("aria-valuetext", `${clockLabel(at)} of ${clockLabel(duration)}`);
  }
  function showPlaying() {
    const on = !source.paused && !source.ended;
    setIconLabel(play, on ? "Pause" : "Play", on ? "pause" : "start");
    frame.classList.toggle("playing", on);
    if (on) frame.classList.add("started");
    wake();
  }
  function showSound() {
    const silent = source.muted || source.volume === 0;
    setIconLabel(sound, silent ? "Unmute" : "Mute", silent ? "muted" : "volume");
    loudness.value = String(source.muted ? 0 : source.volume);
    fill(loudness, "--at", Number(loudness.value));
  }
  let sleep;
  function wake() {
    clearTimeout(sleep);
    frame.classList.remove("idle");
    if (video && !source.paused) sleep = setTimeout(() => frame.classList.add("idle"), IDLE);
  }
  source.addEventListener("loadedmetadata", () => {
    line.max = String(Number.isFinite(source.duration) ? source.duration : 0);
    line.disabled = !Number.isFinite(source.duration);
    showTime();
  });
  source.addEventListener("timeupdate", showTime);
  source.addEventListener("progress", () => {
    const { buffered, duration } = source;
    fill(line, "--loaded", buffered.length ? buffered.end(buffered.length - 1) / duration : 0);
  });
  for (const event of ["play", "pause", "ended"]) source.addEventListener(event, showPlaying);
  for (const event of ["waiting", "playing", "canplay", "pause"])
    source.addEventListener(event, () => frame.classList.toggle("buffering", event === "waiting"));
  source.addEventListener("volumechange", showSound);
  source.addEventListener("error", () => {
    const open = node("a", "Open the file", "button secondary");
    open.href = url;
    open.target = "_blank";
    open.rel = "noopener noreferrer";
    const problem = node("p", null, "player-problem");
    problem.append(icon("alert"), node("span", "This can't be played here"), open);
    frame.classList.add("failed");
    frame.replaceChildren(problem);
  });
  line.addEventListener("input", () => {
    dragging = true;
    seek(Number(line.value));
  });
  line.addEventListener("change", () => (dragging = false));
  loudness.addEventListener("input", () => {
    source.volume = Number(loudness.value);
    source.muted = source.volume === 0;
  });
  rate.addEventListener("click", () => {
    source.playbackRate = nextRate(source.playbackRate);
    rate.textContent = `${source.playbackRate}×`;
    rate.setAttribute("aria-label", `Speed ${source.playbackRate}`);
  });
  rate.setAttribute("aria-label", "Speed 1");

  let wide = () => {};
  if (video) {
    const stage = node("div", null, "player-stage");
    stage.append(source);
    // A mouse plays and pauses by a click on the picture. A finger only brings the controls
    // back: they may have left.
    source.addEventListener("click", () => {
      if (!frame.classList.contains("started") || !matchMedia("(pointer: coarse)").matches) press();
    });
    frame.append(stage, control("Play", "start", "player-start", press));
    // An iPhone shows only the video itself on the whole screen.
    wide = () => {
      if (document.fullscreenElement) document.exitFullscreen();
      else if (frame.requestFullscreen) frame.requestFullscreen().catch(() => {});
      else source.webkitEnterFullscreen?.();
    };
    const whole = control("Full screen", "expand", "player-wide", wide);
    frame.addEventListener("fullscreenchange", () => {
      const on = document.fullscreenElement === frame;
      setIconLabel(whole, on ? "Leave full screen" : "Full screen", on ? "collapse" : "expand");
    });
    bar.append(whole);
    for (const event of ["pointermove", "pointerdown", "focusin"]) frame.addEventListener(event, wake);
  } else {
    const head = node("div", null, "player-title");
    head.append(icon("music"), node("strong", title || "Audio"));
    frame.append(head, source);
  }
  if (tag) frame.append(node("span", tag, "player-tag"));
  frame.append(bar);
  frame.addEventListener("keydown", (event) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const by = { ArrowRight: STEP, ArrowLeft: -STEP }[event.key];
    const onButton = event.target.tagName === "BUTTON";
    if (by && event.target !== loudness) seek(stepTo(source.currentTime, by, source.duration));
    else if (event.key === "k" || (event.key === " " && !onButton)) press();
    else if (event.key === "m") source.muted = !source.muted;
    else if (event.key === "f" && video) wide();
    else return;
    event.preventDefault();
    // What is around a player (a gallery) has arrows of its own.
    event.stopPropagation();
    wake();
  });
  showTime();
  showSound();
  source.src = url;
  return frame;
}
