export function initMermaidAndZoom(onLayout) {
  document.querySelectorAll("pre code.language-mermaid").forEach(function (c) {
    var d = document.createElement("div");
    d.className = "mermaid";
    d.textContent = c.textContent;
    c.parentNode.replaceWith(d);
  });

  var dlg = document.getElementById("a3t_zoom");
  if (!dlg) return;
  var stage = dlg.querySelector(".zoom-stage");
  var shown = null, s = 1, tx = 0, ty = 0, points = new Map(), pinch = null;

  function apply() { shown.style.transform = "translate(" + tx + "px," + ty + "px) scale(" + s + ")"; }
  function place(scale) { var r = stage.getBoundingClientRect(); s = scale; tx = (r.width - shown.w * s) / 2; ty = (r.height - shown.h * s) / 2; apply(); }
  function fit() { var r = stage.getBoundingClientRect(); place(Math.min(r.width / shown.w, r.height / shown.h, 4) * 0.95); }
  function zoomAt(x, y, ns) { ns = Math.min(Math.max(ns, 0.1), 8); tx = x - (x - tx) * (ns / s); ty = y - (y - ty) * (ns / s); s = ns; apply(); }
  function size(el) {
    if (el.naturalWidth) return { w: el.naturalWidth, h: el.naturalHeight };
    var vb = el.viewBox && el.viewBox.baseVal, bb = el.getBoundingClientRect();
    return { w: vb && vb.width ? vb.width : bb.width, h: vb && vb.height ? vb.height : bb.height };
  }
  function open(el) {
    var dim = size(el);
    stage.textContent = "";
    shown = el.cloneNode(true);
    shown.w = dim.w; shown.h = dim.h;
    shown.removeAttribute("style"); shown.removeAttribute("tabindex"); shown.classList.remove("zoomable");
    shown.setAttribute("width", dim.w); shown.setAttribute("height", dim.h);
    stage.appendChild(shown);
    dlg.showModal();
    fit();
  }
  function arm() {
    if (!dlg.showModal) return;
    document.querySelectorAll("#a3t_doc .mermaid svg, #a3t_doc img, .file-preview img").forEach(function (el) {
      if (el.classList.contains("zoomable")) return;
      el.classList.add("zoomable");
      el.setAttribute("tabindex", "0");
      el.addEventListener("click", function (e) { if (e.metaKey || e.ctrlKey) return; e.preventDefault(); open(el); });
      el.addEventListener("keydown", function (e) { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); open(el); } });
    });
  }

  dlg.addEventListener("click", function (e) {
    var b = e.target.closest("[data-zoom]"); if (!b) return;
    if (b.dataset.zoom === "fit") fit(); else if (b.dataset.zoom === "one") place(1); else dlg.close();
  });
  stage.addEventListener("wheel", function (e) {
    e.preventDefault();
    var r = stage.getBoundingClientRect();
    zoomAt(e.clientX - r.left, e.clientY - r.top, s * Math.exp(-e.deltaY * 0.0015));
  }, { passive: false });
  stage.addEventListener("pointerdown", function (e) { stage.setPointerCapture(e.pointerId); points.set(e.pointerId, { x: e.clientX, y: e.clientY }); pinch = null; });
  stage.addEventListener("pointermove", function (e) {
    var last = points.get(e.pointerId); if (!last) return;
    points.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (points.size === 1) { tx += e.clientX - last.x; ty += e.clientY - last.y; apply(); return; }
    var p = Array.from(points.values()), r = stage.getBoundingClientRect();
    var dist = Math.hypot(p[0].x - p[1].x, p[0].y - p[1].y), mx = (p[0].x + p[1].x) / 2 - r.left, my = (p[0].y + p[1].y) / 2 - r.top;
    if (pinch) { tx += mx - pinch.x; ty += my - pinch.y; zoomAt(mx, my, s * dist / pinch.dist); }
    pinch = { dist: dist, x: mx, y: my };
  });
  function lift(e) { points.delete(e.pointerId); pinch = null; }
  stage.addEventListener("pointerup", lift);
  stage.addEventListener("pointercancel", lift);

  if (window.mermaid) {
    window.mermaid.initialize({ startOnLoad: false, theme: "neutral" });
    window.mermaid.run({ querySelector: "#a3t_doc .mermaid" }).then(function () { arm(); onLayout(); }, function () { arm(); onLayout(); });
  } else {
    arm();
  }
}
