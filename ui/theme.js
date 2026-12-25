/* StackDeck 主题：在首帧前套用浅色 / 深色，避免切换时闪一下。 */
(function () {
  "use strict";
  var KEY = "sd-theme";
  var root = document.documentElement;
  var media = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  function normalize(value) { return value === "light" || value === "dark" ? value : "system"; }
  function read() { try { return normalize(localStorage.getItem(KEY)); } catch (_) { return "system"; } }
  function resolve(mode) { return mode === "dark" || (mode === "system" && media && media.matches) ? "dark" : "light"; }
  function paint(mode) { root.setAttribute("data-theme", resolve(mode)); root.setAttribute("data-theme-mode", mode); }
  function apply(mode) { mode = normalize(mode); paint(mode); try { localStorage.setItem(KEY, mode); } catch (_) {} }
  window.SDTheme = { mode: read, apply: apply, paint: paint };
  paint(read());
  if (media) {
    var onChange = function () { if (read() === "system") paint("system"); };
    if (media.addEventListener) media.addEventListener("change", onChange); else if (media.addListener) media.addListener(onChange);
  }
  document.addEventListener("DOMContentLoaded", function () {
    var sel = document.getElementById("theme-select");
    if (!sel || sel.dataset.sdThemeBound === "1") return;
    sel.value = read();
    sel.onchange = function () { if (sel.dataset.sdThemeBound === "1") return; apply(sel.value); };
  });
})();
