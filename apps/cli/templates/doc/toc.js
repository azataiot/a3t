import { normWS } from "./shared.js";

// The current heading is the last one whose top passed under the header.
export function initToc(doc, isCoarse, isDiffActive) {
  var tocStack = document.getElementById("a3t_toc-stack");
  var tocBox = tocStack && tocStack.querySelector(".toc-bars");
  var tocBars = tocStack ? Array.from(tocStack.querySelectorAll(".toc-bar")) : [];
  var tocCard = document.getElementById("a3t_toc-card");
  var spyHeads = Array.from(doc.querySelectorAll("h1[id], h2[id], h3[id], h4[id], h5[id], h6[id]"));
  var hereId = "";

  function setHere(id) {
    if (!id || id === hereId) return;
    hereId = id;
    var idx = tocBars.findIndex(function (b) { return b.dataset.headingId === id; });
    if (idx < 0) return;
    tocBars.forEach(function (b, i) {
      var d = Math.abs(i - idx);
      b.dataset.dist = String(Math.min(d, 3));
      b.classList.toggle("is-here", d === 0);
      if (d === 0) b.setAttribute("aria-current", "location");
      else b.removeAttribute("aria-current");
    });
    var bar = tocBars[idx];
    if (tocBox && (bar.offsetTop < tocBox.scrollTop || bar.offsetTop + bar.offsetHeight > tocBox.scrollTop + tocBox.clientHeight)) {
      tocBox.scrollTop = bar.offsetTop - tocBox.clientHeight / 2;
    }
  }

  var spyFrame = 0;
  function spy() {
    spyFrame = 0;
    if (!spyHeads.length || isDiffActive()) return;
    // A heading on the last screen never reaches the line at 96px, so over the
    // last screen of scroll the line moves down to the bottom of the window.
    var line = 96;
    var maxScroll = document.documentElement.scrollHeight - window.innerHeight;
    var tail = Math.min(maxScroll, window.innerHeight - line);
    var left = maxScroll - window.scrollY;
    if (tail > 0 && left < tail) line += (window.innerHeight - line) * (1 - Math.max(left, 0) / tail);
    var cur = spyHeads[0];
    for (var i = 0; i < spyHeads.length; i++) {
      if (spyHeads[i].getBoundingClientRect().top <= line) cur = spyHeads[i];
      else break;
    }
    setHere(cur.id);
  }
  window.addEventListener("scroll", function () {
    if (!spyFrame) spyFrame = requestAnimationFrame(spy);
  }, { passive: true });
  spy();

  function sectionPreview(id) {
    var h = document.getElementById(id);
    var parts = [];
    var n = h ? h.nextElementSibling : null;
    while (n && !/^H[1-6]$/.test(n.tagName) && parts.join(" ").length < 400) {
      var c = n.cloneNode(true);
      c.querySelectorAll(".h-anchor, .code-head, .inline-peek, .mermaid, svg, script, style").forEach(function (x) { x.remove(); });
      parts.push(c.textContent);
      n = n.nextElementSibling;
    }
    return normWS(parts.join(" ")).slice(0, 320);
  }

  function showTocCard(bar) {
    if (!tocCard) return;
    tocCard.querySelector(".toc-card-title").textContent = bar.textContent.trim();
    tocCard.querySelector(".toc-card-text").textContent = sectionPreview(bar.dataset.headingId);
    tocCard.hidden = false;
    var stackTop = tocStack.getBoundingClientRect().top;
    var r = bar.getBoundingClientRect();
    var top = r.top - stackTop + r.height / 2 - 20;
    var room = window.innerHeight - stackTop - tocCard.offsetHeight - 12;
    tocCard.style.top = Math.max(-stackTop + 60, Math.min(top, room)) + "px";
  }
  function hideTocCard() { if (tocCard) tocCard.hidden = true; }

  if (tocStack) {
    tocBars.forEach(function (bar) {
      bar.addEventListener("mouseenter", function () { showTocCard(bar); });
      bar.addEventListener("focus", function () { showTocCard(bar); });
    });
    tocStack.addEventListener("mouseleave", function () {
      if (!tocStack.contains(document.activeElement)) hideTocCard();
    });
    tocStack.addEventListener("focusout", function (e) {
      if (!tocStack.contains(e.relatedTarget)) hideTocCard();
    });
    var armed = null;
    tocStack.addEventListener("click", function (e) {
      var bar = e.target.closest(".toc-bar");
      if (isCoarse && e.detail && bar && armed !== bar) {
        e.preventDefault();
        armed = bar;
        showTocCard(bar);
      } else { armed = null; hideTocCard(); }
    });
    tocStack.addEventListener("keydown", function (e) {
      if (e.key === "Escape") { e.stopPropagation(); armed = null; hideTocCard(); }
    });
  }

  return { tocBars: tocBars };
}
