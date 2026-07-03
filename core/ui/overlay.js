// Overlay-таблетка: слушает события Rust-ядра и анимирует waveform.
const { listen } = window.__TAURI__.event;
const { invoke } = window.__TAURI__.core;

const bars = [...document.querySelectorAll("#wave span")];
const wave = document.getElementById("wave");
const spinner = document.getElementById("spinner");
const status = document.getElementById("status");

// Акцентный цвет из конфига
invoke("get_config")
  .then((cfg) => {
    if (cfg?.ui?.accent_color) {
      document.documentElement.style.setProperty("--accent", cfg.ui.accent_color);
    }
  })
  .catch(() => {});

function show(el) { el.classList.remove("hidden"); }
function hide(el) { el.classList.add("hidden"); }

function resetToWave() {
  show(wave);
  hide(spinner);
  hide(status);
  bars.forEach((b) => (b.style.transform = "scaleY(0.15)"));
}

// Каждая полоска чуть по-своему реагирует на громкость — «живой» вид
const jitter = bars.map((_, i) => 0.55 + 0.45 * Math.sin(i * 1.7 + 0.5));
let lastFrame = 0;

listen("recording-start", resetToWave);

listen("volume-level", (e) => {
  const now = performance.now();
  if (now - lastFrame < 66) return; // ограничиваем ~15 fps
  lastFrame = now;
  const v = Math.min(1, Math.max(0, e.payload));
  bars.forEach((b, i) => {
    const wobble = 0.85 + Math.random() * 0.3;
    const h = Math.max(0.15, v * jitter[i] * wobble);
    b.style.transform = `scaleY(${h.toFixed(3)})`;
  });
});

listen("processing", () => {
  hide(wave);
  hide(status);
  show(spinner);
});

listen("recognized-text", (e) => {
  hide(wave);
  hide(spinner);
  status.textContent = e.payload;
  show(status);
});

listen("overlay-hide", resetToWave);
