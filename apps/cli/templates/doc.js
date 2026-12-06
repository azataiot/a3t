(function () {
  "use strict";

  var doc = document.getElementById("a3t_doc");
  if (!doc) return;

  var docUrl = doc.dataset.docUrl || location.pathname;
  var replyUrl = doc.dataset.replyUrl || (docUrl + "/reply");
  var diffUrl = doc.dataset.diffUrl || (docUrl + "/diff");
  var revUrl = doc.dataset.revUrl || (docUrl + "/rev");
  var isCoarse = matchMedia("(pointer: coarse)").matches;
  var WIDE_BP = 1180;

  function isEditable(el) {
    if (!el || el.nodeType !== 1) return false;
    var tag = el.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable;
  }

  var toast = window.a3t.toast;
  var copyText = window.a3t.copyText;

  function normWS(s) {
    return String(s || "").replace(/\s+/g, " ").trim();
  }

  /* ------------------------------------------------ 1. Mermaid & Lightbox */
  document.querySelectorAll("pre code.language-mermaid").forEach(function (c) {
    var d = document.createElement("div");
    d.className = "mermaid";
    d.textContent = c.textContent;
    c.parentNode.replaceWith(d);
  });

  (function () {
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
      mermaid.initialize({ startOnLoad: false, theme: "neutral" });
      mermaid.run({ querySelector: "#a3t_doc .mermaid" }).then(function () { arm(); layoutComments(); }, function () { arm(); layoutComments(); });
    } else {
      arm();
    }
  }());

  /* -------------------------------------- 2. Heading anchors & Code Copy */
  function enhanceHeadingsAndCode() {
    doc.querySelectorAll("h1[id], h2[id], h3[id], h4[id]").forEach(function (h) {
      if (h.querySelector(".h-anchor")) return;
      var a = document.createElement("a");
      a.className = "h-anchor";
      a.href = "#" + h.id;
      a.textContent = "#";
      a.setAttribute("aria-label", "Copy section link");
      a.addEventListener("click", function (e) {
        e.preventDefault();
        var url = location.origin + docUrl + "#" + h.id;
        history.replaceState(null, "", "#" + h.id);
        copyText(url, "Section link copied");
      });
      h.appendChild(a);
    });
  }
  enhanceHeadingsAndCode();

  document.addEventListener("click", function (e) {
    var copyBtn = e.target.closest("[data-copy-code]");
    if (copyBtn) {
      var pre = copyBtn.closest(".code-block") && copyBtn.closest(".code-block").querySelector("pre code");
      if (pre) {
        copyText(pre.textContent, "Code copied", function () {
          copyBtn.textContent = "Copied";
          setTimeout(function () { copyBtn.textContent = "Copy"; }, 1400);
        });
      }
      return;
    }
    var valueBtn = e.target.closest("[data-copy-value]");
    if (valueBtn) {
      copyText(valueBtn.dataset.copyValue, valueBtn.dataset.copyToast);
      return;
    }
    var linkBtn = e.target.closest("[data-copy-link]");
    if (linkBtn) {
      var hash = linkBtn.dataset.copyLink;
      copyText(location.origin + docUrl + hash, "Comment link copied");
    }
  });

  // An open modal dialog or popover takes Escape itself, so one press
  // closes only the topmost control.
  function layerOpen() {
    if (document.querySelector("dialog[open]")) return true;
    try { return !!document.querySelector(":popover-open"); } catch (_) { return false; }
  }
  /* ----------------------------- 3. Anchor Engine, Highlights & Margin Rail */
  var activeThreadId = null;
  var hideResolved = false;

  function buildTextIndex(root) {
    var nodes = [];
    var full = "";
    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: function (node) {
        var p = node.parentElement;
        if (!p) return NodeFilter.FILTER_REJECT;
        if (p.closest(".q-card, .code-head, .patch-view, .h-anchor, .mermaid, .inline-peek")) return NodeFilter.FILTER_REJECT;
        return node.nodeValue ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT;
      }
    });
    var n;
    while ((n = walker.nextNode())) {
      var raw = n.nodeValue;
      var start = full.length;
      full += raw;
      nodes.push({ node: n, start: start, end: full.length });
    }
    // Build whitespace-collapsed index mapping back to raw offsets.
    var norm = "";
    var map = [];
    var inWs = false;
    for (var i = 0; i < full.length; i++) {
      var ch = full[i];
      if (/\s/.test(ch)) {
        if (!inWs && norm.length > 0) {
          norm += " ";
          map.push(i);
          inWs = true;
        }
      } else {
        norm += ch;
        map.push(i);
        inWs = false;
      }
    }
    return { nodes: nodes, full: full, norm: norm, map: map };
  }

  function nearestSectionId(node) {
    var el = node && node.nodeType === 1 ? node : node && node.parentElement;
    if (!el) return "";
    var headings = Array.from(doc.querySelectorAll("h1[id], h2[id], h3[id], h4[id]"));
    var best = "";
    for (var i = 0; i < headings.length; i++) {
      var rel = headings[i].compareDocumentPosition(el);
      if (headings[i] === el || (rel & Node.DOCUMENT_POSITION_FOLLOWING)) {
        best = headings[i].id;
      } else {
        break;
      }
    }
    return best;
  }

  function captureAnchor(range, text) {
    var idx = buildTextIndex(doc);
    var q = normWS(text);
    if (!q) return { before: "", after: "", nth: 1, section: "" };
    // Compute exact normalized position of the range start, including when
    // startContainer is an Element node (triple-click).
    var rawStart = -1;
    for (var i = 0; i < idx.nodes.length; i++) {
      var item = idx.nodes[i];
      if (item.node === range.startContainer) {
        rawStart = item.start + range.startOffset;
        break;
      }
      if (range.startContainer.nodeType !== Node.TEXT_NODE && range.intersectsNode(item.node)) {
        rawStart = item.start;
        break;
      }
    }
    var occurrences = [];
    var pos = 0;
    while ((pos = idx.norm.indexOf(q, pos)) !== -1) {
      occurrences.push(pos);
      pos += 1;
    }
    var chosenIdx = 0;
    if (occurrences.length > 1 && rawStart >= 0) {
      var bestDist = Infinity;
      occurrences.forEach(function (occ, k) {
        var dist = Math.abs(idx.map[occ] - rawStart);
        if (dist < bestDist) { bestDist = dist; chosenIdx = k; }
      });
    }
    var at = occurrences.length ? occurrences[chosenIdx] : -1;
    var before = at > 0 ? idx.norm.slice(Math.max(0, at - 48), at).trim() : "";
    var after = at >= 0 ? idx.norm.slice(at + q.length, at + q.length + 48).trim() : "";
    return {
      before: before,
      after: after,
      nth: chosenIdx + 1,
      section: nearestSectionId(range.startContainer)
    };
  }

  function findMatchInIndex(idx, quote, before, after, nth) {
    var q = normWS(quote);
    if (!q) return null;
    var matches = [];
    var pos = 0;
    while ((pos = idx.norm.indexOf(q, pos)) !== -1) {
      matches.push(pos);
      pos += 1;
    }
    if (!matches.length) return null;
    if (matches.length === 1) return { normStart: matches[0], normEnd: matches[0] + q.length };

    var bNorm = normWS(before);
    var aNorm = normWS(after);
    if (bNorm || aNorm) {
      var best = -1, bestScore = 0;
      matches.forEach(function (m) {
        var score = 0;
        var prev = idx.norm.slice(Math.max(0, m - 64), m).trim();
        var next = idx.norm.slice(m + q.length, m + q.length + 64).trim();
        if (bNorm && prev.endsWith(bNorm)) score += 3;
        else if (bNorm && prev.indexOf(bNorm.slice(-20)) !== -1) score += 1;
        if (aNorm && next.startsWith(aNorm)) score += 3;
        else if (aNorm && next.indexOf(aNorm.slice(0, 20)) !== -1) score += 1;
        if (score > bestScore) { bestScore = score; best = m; }
      });
      if (best !== -1) return { normStart: best, normEnd: best + q.length };
    }

    var pick = Math.max(0, Math.min((nth || 1) - 1, matches.length - 1));
    return { normStart: matches[pick], normEnd: matches[pick] + q.length };
  }

  function unwrapHighlights() {
    doc.querySelectorAll("mark.hl").forEach(function (m) {
      var parent = m.parentNode;
      while (m.firstChild) parent.insertBefore(m.firstChild, m);
      parent.removeChild(m);
      parent.normalize();
    });
    doc.querySelectorAll(".inline-peek").forEach(function (p) { p.remove(); });
  }

  function wrapRangeInTextIndex(idx, rawStart, rawEnd, thread) {
    var firstMark = null;
    var affected = [];
    for (var i = 0; i < idx.nodes.length; i++) {
      var item = idx.nodes[i];
      if (item.end <= rawStart || item.start >= rawEnd) continue;
      affected.push({
        node: item.node,
        from: Math.max(0, rawStart - item.start),
        to: Math.min(item.end - item.start, rawEnd - item.start)
      });
    }
    affected.forEach(function (seg) {
      if (seg.to <= seg.from) return;
      var range = document.createRange();
      range.setStart(seg.node, seg.from);
      range.setEnd(seg.node, seg.to);
      var mark = document.createElement("mark");
      mark.className = "hl" + (thread.open ? " is-open" : " is-closed") + (thread.intent === "delete" ? " is-strike" : "");
      mark.dataset.threadId = thread.id;
      mark.tabIndex = 0;
      mark.setAttribute("role", "button");
      mark.setAttribute("aria-label", "Comment by " + thread.author + ": " + thread.body.slice(0, 80));
      try {
        range.surroundContents(mark);
        if (!firstMark) firstMark = mark;
      } catch (_) {}
    });
    return firstMark;
  }

  function readThreadsFromDOM() {
    var list = [];
    document.querySelectorAll("#a3t_thread-list .thread[data-thread-id]").forEach(function (el) {
      var whoEl = el.querySelector(".who b");
      var sayEl = el.querySelector(".say");
      list.push({
        el: el,
        id: el.dataset.threadId,
        open: el.dataset.open === "true",
        status: el.dataset.status || "open",
        quote: el.dataset.quote || "",
        before: el.dataset.before || "",
        after: el.dataset.after || "",
        nth: parseInt(el.dataset.nth || "1", 10) || 1,
        section: el.dataset.section || "",
        intent: el.dataset.intent || "",
        canEdit: el.dataset.canEdit === "true",
        author: whoEl ? whoEl.textContent : "",
        body: sayEl ? sayEl.textContent : ""
      });
    });
    return list;
  }

  var anchoredMap = new Map();

  function applyHighlightsAndMargin() {
    unwrapHighlights();
    anchoredMap.clear();
    var threads = readThreadsFromDOM();
    var sectionCounts = new Map();

    threads.forEach(function (t) {
      var orphanBadge = t.el.querySelector("[data-orphan-badge]");
      var isOrphan = false;
      var anchorEl = null;

      if (t.quote) {
        var idx = buildTextIndex(doc);
        var match = findMatchInIndex(idx, t.quote, t.before, t.after, t.nth);
        if (match && match.normEnd > match.normStart) {
          var rawStart = idx.map[match.normStart];
          var rawEnd = idx.map[match.normEnd - 1] + 1;
          anchorEl = wrapRangeInTextIndex(idx, rawStart, rawEnd, t);
        }
        if (!anchorEl) {
          isOrphan = true;
          if (t.section) {
            anchorEl = document.getElementById(t.section);
          }
        }
      } else if (t.section) {
        anchorEl = document.getElementById(t.section);
      }

      if (orphanBadge) orphanBadge.hidden = !isOrphan;
      t.isOrphan = isOrphan;
      t.anchorEl = anchorEl;
      anchoredMap.set(t.id, t);

      if (t.open) {
        var sec = t.section || (anchorEl ? nearestSectionId(anchorEl) : "");
        if (sec) sectionCounts.set(sec, (sectionCounts.get(sec) || 0) + 1);
      }
    });

    markTocBars(sectionCounts);

    document.body.classList.toggle("hide-resolved", hideResolved);
    restoreExpanded();
    layoutComments();
  }

  function markTocBars(sectionCounts) {
    document.querySelectorAll(".toc-bar").forEach(function (bar) {
      bar.classList.toggle("has-open", sectionCounts.has(bar.dataset.headingId));
    });
  }

  var expandedIds = new Set();
  function setExpanded(el, on) {
    if (!el || !el.classList.contains("is-open")) return;
    el.classList.toggle("is-expanded", on);
    var b = el.querySelector("[data-thread-expand]");
    if (b) {
      b.setAttribute("aria-expanded", String(on));
      b.textContent = on ? "Close" : "Open";
    }
    if (on) expandedIds.add(el.id);
    else expandedIds.delete(el.id);
  }
  function restoreExpanded() {
    var col = document.getElementById("a3t_comments");
    if (col) col.classList.add("is-live");
    document.querySelectorAll("#a3t_thread-list .thread.is-open").forEach(function (el) {
      setExpanded(el, expandedIds.has(el.id));
    });
  }

  // Each card sits beside its anchor when the column is beside the doc. A card
  // with no anchor goes to the top. The DOM order follows, so Tab order matches.
  var placeFrame = 0;
  function schedulePlace() {
    if (placeFrame) return;
    placeFrame = requestAnimationFrame(function () { placeFrame = 0; layoutComments(); });
  }
  var cardSizes = "ResizeObserver" in window ? new ResizeObserver(schedulePlace) : null;

  function layoutComments() {
    var list = document.querySelector("#a3t_thread-list .threads");
    if (!list) return;
    var items = Array.from(list.children).filter(function (el) { return el.dataset.threadId; });
    var base = list.getBoundingClientRect().top;
    var placed = items.map(function (el, i) {
      var t = anchoredMap.get(el.dataset.threadId);
      var a = t && t.anchorEl;
      var y = a && a.getClientRects().length ? a.getBoundingClientRect().top - base : null;
      return { el: el, y: y, i: i };
    });
    placed.sort(function (a, b) {
      if ((a.y === null) !== (b.y === null)) return a.y === null ? -1 : 1;
      return (a.y || 0) - (b.y || 0) || a.i - b.i;
    });
    var moved = placed.some(function (p, i) { return p.el !== items[i]; });
    if (moved && !list.contains(document.activeElement)) {
      placed.forEach(function (p) { list.appendChild(p.el); });
    }
    if (cardSizes) items.forEach(function (el) { cardSizes.observe(el); });

    if (window.innerWidth < WIDE_BP) {
      list.classList.remove("is-placed");
      list.style.height = "";
      items.forEach(function (el) { el.style.top = ""; });
      return;
    }
    list.classList.add("is-placed");
    var cursor = 0;
    placed.forEach(function (p) {
      if (!p.el.offsetParent) return;
      var y = Math.max(p.y || 0, cursor);
      p.el.style.top = y + "px";
      cursor = y + p.el.offsetHeight + 10;
    });
    list.style.height = cursor + "px";
  }

  function focusThread(id, scrollToMark) {
    if (!/^c-[A-Za-z0-9-]+$/.test(String(id || ""))) return;
    if (window.innerWidth >= WIDE_BP || scrollToMark) document.dispatchEvent(new Event("a3t-open-comments"));
    activeThreadId = id;
    document.querySelectorAll("mark.hl.is-active, .thread.is-active").forEach(function (el) {
      el.classList.remove("is-active");
    });
    var marks = doc.querySelectorAll("mark.hl[data-thread-id=\"" + id + "\"]");
    marks.forEach(function (m) { m.classList.add("is-active"); });
    var tEl = document.getElementById(id);
    if (tEl) tEl.classList.add("is-active");

    if (scrollToMark && marks.length) {
      var raw = marks[0].closest("[data-pierre-patch] > pre[hidden]");
      if (raw) raw.parentElement.querySelector('[data-patch-mode="raw"]')?.click();
      marks[0].scrollIntoView({ behavior: "smooth", block: "center" });
    } else if (tEl && window.innerWidth >= WIDE_BP) {
      tEl.scrollIntoView({ behavior: "smooth", block: "nearest" });
    }
  }

  function openMobilePeek(mark, id) {
    doc.querySelectorAll(".inline-peek").forEach(function (p) { p.remove(); });
    var t = anchoredMap.get(id);
    if (!t) return;
    var block = mark.closest("p, li, blockquote, td, th, h1, h2, h3, h4, pre") || mark;
    var peek = document.createElement("div");
    peek.className = "inline-peek";
    var top = document.createElement("div");
    top.className = "m-head";
    var b = document.createElement("strong");
    b.textContent = t.author;
    top.appendChild(b);
    var closeBtn = document.createElement("button");
    closeBtn.type = "button";
    closeBtn.className = "m-act";
    closeBtn.textContent = "Close";
    closeBtn.addEventListener("click", function () { peek.remove(); });
    top.appendChild(closeBtn);
    peek.appendChild(top);
    var p = document.createElement("p");
    p.className = "m-body";
    p.textContent = t.body;
    peek.appendChild(p);
    var link = document.createElement("a");
    link.className = "m-act";
    link.href = "#" + id;
    link.textContent = "Reply or resolve in thread ↓";
    link.addEventListener("click", function () { peek.remove(); });
    peek.appendChild(link);
    block.insertAdjacentElement("afterend", peek);
  }

  doc.addEventListener("click", function (e) {
    var mark = e.target.closest("mark.hl");
    if (!mark) return;
    var id = mark.dataset.threadId;
    if (window.innerWidth < WIDE_BP) {
      focusThread(id, false);
      openMobilePeek(mark, id);
      return;
    }
    setExpanded(document.getElementById(id), true);
    layoutComments();
    focusThread(id, false);
  });

  /* ------------------------------------------------- 4. Layout on Resize */
  var resizeTimer = 0;
  window.addEventListener("resize", function () {
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(layoutComments, 120);
  });

  /* ------------------------------ 5. Selection Pill, Hover + & Comment Card */
  var bar = document.getElementById("a3t_comment-bar");
  var tpl = document.getElementById("a3t_comment-card");
  var bottomQuote = document.getElementById("a3t_quote");
  var card = null, picked = null, selTimer = 0, reads = 0, inFlightMutations = 0, mutationSeq = 0;

  function makeCommentId() {
    if (window.crypto && crypto.randomUUID) {
      return "c-" + crypto.randomUUID().replace(/-/g, "");
    }
    if (window.crypto && crypto.getRandomValues) {
      var bytes = new Uint8Array(16);
      crypto.getRandomValues(bytes);
      return "c-" + Array.from(bytes, function (b) {
        return b.toString(16).padStart(2, "0");
      }).join("");
    }
    return "";
  }

  function draftKey(quote) {
    return "a3t-draft:" + location.pathname + ":" + normWS(quote).slice(0, 60);
  }

  function selectedRange() {
    var s = getSelection();
    if (!s || s.isCollapsed || !s.rangeCount || !doc.contains(s.anchorNode) || !doc.contains(s.focusNode)) return null;
    var text = normWS(String(s));
    if (!text) return null;
    var range = s.getRangeAt(0);
    var rects = range.getClientRects();
    var first = rects.length ? rects[0] : range.getBoundingClientRect();
    var last = rects.length ? rects[rects.length - 1] : first;
    return {
      text: text,
      range: range.cloneRange(),
      rect: range.getBoundingClientRect(),
      first: first,
      last: last
    };
  }

  function placeFloating(el, rect, under, centre) {
    var w = el.offsetWidth, h = el.offsetHeight, view = document.documentElement.clientWidth;
    var x = rect.left + scrollX + (centre ? rect.width / 2 - w / 2 : 0);
    var y = under ? rect.bottom + scrollY + 8 : rect.top + scrollY - h - 8;
    if (!under && y < scrollY + 60) y = rect.bottom + scrollY + 8;
    el.style.left = Math.max(scrollX + 8, Math.min(x, scrollX + view - w - 8)) + "px";
    el.style.top = Math.max(scrollY + 8, y) + "px";
  }

  function closeCard() {
    if (card) { card.remove(); card = null; }
  }

  function parseHtml(t) {
    return new DOMParser().parseFromString(t, "text/html");
  }

  function swapDocSections(page, submitted) {
    if (cardSizes) cardSizes.disconnect();
    var nextDoc = page.getElementById("a3t_doc");
    var sections = ["#a3t_thread-list", "#a3t_hdr-decision", "#a3t_mobile-bar"];
    if (nextDoc && nextDoc.dataset.blob === doc.dataset.blob) {
      syncQuestionCards(page, submitted);
      sections.push(".doc-meta");
    } else if (revBanner) {
      revBanner.hidden = false;
    }
    sections.forEach(function (sel) {
      var now = document.querySelector(sel), next = page.querySelector(sel);
      if (now && next) now.replaceWith(next);
    });
    if (nextDoc) {
      doc.dataset.open = nextDoc.dataset.open;
      doc.dataset.sent = nextDoc.dataset.sent;
      doc.dataset.rounds = nextDoc.dataset.rounds;
    }
    wireDecisionControl();
    wireHideResolved();
    if (pageCompose) setPageCompose(!pageCompose.hidden, true);
    applyHighlightsAndMargin();
  }

  function refreshPage() {
    var mine = ++reads;
    return fetch(docUrl)
      .then(function (r) { return r.ok ? r.text() : Promise.reject(); })
      .then(parseHtml)
      .then(function (page) {
        if (page && mine === reads && page.getElementById("a3t_doc")) swapDocSections(page);
      })
      .catch(function () {});
  }

  function applyFetchedPage(page, mine) {
    if (mine === reads && page && page.getElementById("a3t_doc")) {
      swapDocSections(page);
      return Promise.resolve();
    }
    if (inFlightMutations > 1) return Promise.resolve();
    return refreshPage();
  }

  function openCommentCard(opts) {
    if (!tpl || !window.fetch) return;
    var commentId = makeCommentId();
    if (!commentId) return;
    if (bar) bar.hidden = true;
    closeCard();

    card = tpl.content.firstElementChild.cloneNode(true);
    card.querySelector("[name=id]").value = commentId;
    card.querySelector("[name=quote]").value = opts.text;
    card.querySelector("[name=before]").value = opts.anchor.before || "";
    card.querySelector("[name=after]").value = opts.anchor.after || "";
    card.querySelector("[name=nth]").value = String(opts.anchor.nth || 1);
    card.querySelector("[name=section]").value = opts.anchor.section || "";
    card.querySelector("[name=intent]").value = opts.intent || "";

    var qEl = card.querySelector(".quote");
    qEl.textContent = opts.text;
    if (opts.intent === "delete") qEl.classList.add("is-strike");

    var ta = card.querySelector("textarea");
    var key = draftKey(opts.text);
    var saved = "";
    try { saved = localStorage.getItem(key) || ""; } catch (_) {}
    if (saved) {
      ta.value = saved;
    } else if (opts.intent === "delete") {
      ta.value = "Remove this.";
    }

    ta.addEventListener("input", function () {
      try {
        if (ta.value.trim()) localStorage.setItem(key, ta.value);
        else localStorage.removeItem(key);
      } catch (_) {}
    });

    document.body.appendChild(card);
    placeFloating(card, opts.rect, true, false);
    ta.focus({ preventScroll: true });
    if (opts.intent === "delete" && !saved) ta.select();

    card.addEventListener("submit", function (e) {
      e.preventDefault();
      var form = e.target;
      var button = form.querySelector("[type=submit]");
      var error = form.querySelector(".card-error");
      button.disabled = true;
      error.hidden = true;
      var mine = ++reads;
      inFlightMutations++;
      mutationSeq++;
      fetch(docUrl, { method: "POST", body: new URLSearchParams(new FormData(form)) })
        .then(function (r) { return r.text().then(function (t) { return { ok: r.ok, page: parseHtml(t) }; }); })
        .then(function (res) {
          if (!res.ok) {
            var why = res.page.querySelector(".oops p");
            throw new Error(why ? why.textContent : "");
          }
          try { localStorage.removeItem(key); } catch (_) {}
          if (window.innerWidth >= WIDE_BP) document.dispatchEvent(new Event("a3t-open-comments"));
          if (card === form) {
            closeCard();
            getSelection().removeAllRanges();
          }
          return applyFetchedPage(res.page, mine);
        })
        .catch(function (x) {
          error.textContent = x.message || "The comment was not saved. Try again.";
          error.hidden = false;
          button.disabled = false;
        })
        .finally(function () {
          inFlightMutations = Math.max(0, inFlightMutations - 1);
        });
    });

    card.querySelector("[data-card=cancel]").addEventListener("click", closeCard);
    card.addEventListener("keydown", function (e) {
      if (e.key === "Escape") { e.stopPropagation(); closeCard(); }
      else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) { e.preventDefault(); card.requestSubmit(); }
    });
  }

  document.addEventListener("selectionchange", function () {
    clearTimeout(selTimer);
    selTimer = setTimeout(function () {
      if (card) return;
      picked = selectedRange();
      if (picked && bottomQuote) bottomQuote.value = picked.text;
      if (!bar) return;
      bar.hidden = !picked;
      if (picked) {
        placeFloating(bar, isCoarse ? picked.last : picked.first, isCoarse, true);
      }
    }, 120);
  });

  if (bar) {
    bar.addEventListener("mousedown", function (e) { e.preventDefault(); });
    bar.addEventListener("click", function (e) {
      var btn = e.target.closest("[data-sel]");
      if (!btn || !picked) return;
      var action = btn.dataset.sel;
      if (action === "copy") {
        copyText(picked.text, "Selection copied");
        bar.hidden = true;
        return;
      }
      var anchor = captureAnchor(picked.range, picked.text);
      openCommentCard({
        text: picked.text,
        rect: picked.rect,
        anchor: anchor,
        intent: action === "delete" ? "delete" : ""
      });
    });
  }

  /* ------------------------------ 6. Inline Thread & Question Async Actions */
  document.addEventListener("click", function (e) {
    var expandBtn = e.target.closest("[data-thread-expand]");
    if (expandBtn) {
      var th = expandBtn.closest(".thread");
      setExpanded(th, !th.classList.contains("is-expanded"));
      layoutComments();
      return;
    }
    var replyBtn = e.target.closest("[data-thread-reply]");
    if (replyBtn) {
      var f = document.querySelector("[data-reply-form=\"" + replyBtn.dataset.threadReply + "\"]");
      if (f) {
        f.hidden = !f.hidden;
        if (!f.hidden) setExpanded(f.closest(".thread"), true);
        layoutComments();
        if (!f.hidden) f.querySelector("textarea").focus();
      }
      return;
    }
    var pageBtn = e.target.closest("[data-page-comment]");
    if (pageBtn) {
      setPageCompose(pageCompose && pageCompose.hidden);
      return;
    }
    var shut = e.target.closest("#a3t_thread-list .thread.is-open:not(.is-expanded)");
    if (shut && !e.target.closest("a, button, input, textarea, select, label, form")) {
      var sel = getSelection();
      if (sel && !sel.isCollapsed) return;
      setExpanded(shut, true);
      layoutComments();
      // Below the doc, the quote is far from the card, so the card stays in view.
      var beside = window.innerWidth >= WIDE_BP;
      focusThread(shut.id, beside);
      if (!beside) shut.scrollIntoView({ behavior: "smooth", block: "nearest" });
      return;
    }
    var editBtn = e.target.closest("[data-thread-edit]");
    if (editBtn) {
      var ef = document.querySelector("[data-edit-form=\"" + editBtn.dataset.threadEdit + "\"]");
      if (ef) { ef.hidden = !ef.hidden; if (!ef.hidden) ef.querySelector("textarea").focus(); }
      return;
    }
    var cancelBtn = e.target.closest("[data-cancel-inline]");
    if (cancelBtn) {
      var form = cancelBtn.closest("form");
      if (form) form.hidden = true;
    }
  });

  function focusQuestion(target) {
    if (!target) return;
    history.replaceState(null, "", "#" + target.id);
    target.focus({ preventScroll: true });
    target.scrollIntoView({ block: "center" });
  }

  document.addEventListener("click", function (event) {
    var link = event.target.closest("a#a3t_review-questions, a.q-skip");
    if (!link || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    focusQuestion(document.getElementById(link.hash.slice(1)));
  });

  function syncQuestionCards(page, submitted) {
    doc.querySelectorAll(".q-card").forEach(function (card) {
      var fresh = page.getElementById(card.id);
      if (!fresh) return;
      if (card === submitted || fresh.classList.contains("is-answered") !== card.classList.contains("is-answered")) {
        card.replaceWith(fresh.cloneNode(true));
        return;
      }
      // Preserve unsaved choices and notes while reconciling navigation.
      var next = fresh.querySelector(".q-skip");
      var skip = card.querySelector(".q-skip");
      if (skip) skip.remove();
      var save = card.querySelector(".q-save");
      if (next) save.before(next.cloneNode(true));
      save.textContent = fresh.querySelector(".q-save").textContent;
    });
  }

  document.addEventListener("input", function (event) {
    if (event.target.matches(".q-custom-text")) {
      event.target.closest(".q-custom").querySelector("[name=choices]").checked = true;
    }
  });

  function questionDraft(card) {
    var choices = Array.from(card.querySelectorAll("[name=choices]"));
    var note = card.querySelector(".q-note");
    var custom = card.elements.custom_choice;
    return {
      id: card.id,
      schema: JSON.stringify([
        card.querySelector("legend").textContent, card.classList.contains("is-answered"),
        choices.map(input => [input.type, input.value, input.defaultChecked]), note.defaultValue, custom?.defaultValue
      ]),
      dirty: choices.some(input => input.checked !== input.defaultChecked) || note.value !== note.defaultValue || custom?.value !== custom?.defaultValue,
      selected: choices.filter(input => input.checked).map(input => input.value),
      custom: custom?.value,
      note: note.value
    };
  }

  function reloadQuestions(target, submitted) {
    var drafts = Array.from(doc.querySelectorAll(".q-card"))
      .filter(card => card !== submitted).map(questionDraft).filter(draft => draft.dirty);
    history.replaceState({ ...history.state, questionDrafts: drafts }, "", "#" + target.id);
    location.reload();
  }

  if (history.state && history.state.questionDrafts) {
    var { questionDrafts, ...otherState } = history.state;
    history.replaceState(otherState, "");
    for (var draft of questionDrafts) {
      var cardToRestore = document.getElementById(draft.id);
      if (!cardToRestore || questionDraft(cardToRestore).schema !== draft.schema) continue;
      cardToRestore.querySelectorAll("[name=choices]").forEach(input => { input.checked = draft.selected.includes(input.value); });
      if (cardToRestore.elements.custom_choice) cardToRestore.elements.custom_choice.value = draft.custom;
      cardToRestore.querySelector(".q-note").value = draft.note;
    }
    requestAnimationFrame(() => focusQuestion(document.getElementById(location.hash.slice(1)) || document.getElementById("a3t_review-questions")));
  }

  var savingQuestion = false;

  document.addEventListener("submit", async function (event) {
    var form = event.target.closest(".q-card");
    if (!form || !window.fetch) return;
    event.preventDefault();
    var button = form.querySelector(".q-save");
    if (savingQuestion) return;
    savingQuestion = true;
    inFlightMutations++;
    mutationSeq++;
    var status = form.querySelector(".q-status");
    var editing = form.classList.contains("is-answered");
    doc.querySelectorAll(".q-save").forEach(function (save) { save.disabled = true; });
    status.textContent = "Saving answer…";
    try {
      var response = await fetch(form.action, { method: "POST", body: new URLSearchParams(new FormData(form)) });
      var page = parseHtml(await response.text());
      if (!response.ok) {
        var error = page.querySelector(".oops p");
        throw new Error(error ? error.textContent : "Save failed. Try again.");
      }
      var saved = page.getElementById(form.id);
      if (!saved || !saved.classList.contains("is-answered")) throw new Error("The question changed. Reload to review it.");
      ++reads;
      var cards = Array.from(page.querySelectorAll(".q-card"));
      var position = cards.findIndex(function (card) { return card.id === form.id; });
      var rest = cards.slice(position + 1).concat(cards.slice(0, position));
      var next = rest.find(function (card) { return !card.classList.contains("is-answered"); });
      var target = editing ? saved : next || page.getElementById("a3t_review-questions");
      if (page.getElementById("a3t_doc").dataset.blob !== doc.dataset.blob) {
        reloadQuestions(target, form);
        return;
      }
      swapDocSections(page, form);
      focusQuestion(document.getElementById(target.id));
      toast("Answer saved");
    } catch (error) {
      status.textContent = error.message || "Save failed. Try again.";
      button.disabled = false;
      button.focus();
    } finally {
      inFlightMutations = Math.max(0, inFlightMutations - 1);
      savingQuestion = false;
      doc.querySelectorAll(".q-save").forEach(function (save) { save.disabled = false; });
    }
  });

  document.addEventListener("submit", function (e) {
    var form = e.target.closest("[data-async-form]");
    if (!form || !window.fetch) return;
    e.preventDefault();
    var btn = form.querySelector("[type=submit]");
    if (btn) btn.disabled = true;
    var body = new URLSearchParams();
    new FormData(form).forEach(function (val, key) { body.append(key, String(val)); });
    var mine = ++reads;
    inFlightMutations++;
    mutationSeq++;
    fetch(form.action, { method: "POST", body: body })
      .then(function (r) { return r.text().then(function (t) { return { ok: r.ok, page: parseHtml(t) }; }); })
      .then(function (res) {
        if (!res.ok) throw new Error();
        return applyFetchedPage(res.page, mine);
      })
      .catch(function () {
        if (btn) btn.disabled = false;
        toast("Action failed. Try again.");
      })
      .finally(function () {
        inFlightMutations = Math.max(0, inFlightMutations - 1);
      });
  });

  var pageCompose = document.getElementById("a3t_page-compose");
  function setPageCompose(open, keepFocus) {
    if (!pageCompose) return;
    pageCompose.hidden = !open;
    document.querySelectorAll("[data-page-comment]").forEach(function (b) {
      b.setAttribute("aria-expanded", String(open));
    });
    layoutComments();
    if (open && !keepFocus) pageCompose.querySelector("textarea").focus();
  }
  if (pageCompose) {
    var typed = Array.from(pageCompose.querySelectorAll("input[type=text], textarea")).some(function (f) { return f.value.trim(); });
    setPageCompose(typed, true);
  }

  function wireHideResolved() {
    var btn = document.getElementById("a3t_toggle-resolved");
    if (!btn) return;
    btn.setAttribute("aria-pressed", String(hideResolved));
    btn.textContent = hideResolved ? "Show resolved" : "Hide resolved";
    btn.onclick = function () {
      hideResolved = !hideResolved;
      wireHideResolved();
      applyHighlightsAndMargin();
    };
  }
  wireHideResolved();

  /* ------------------------------------------- 7. Split DecisionControl */
  function wireDecisionControl() {
    document.querySelectorAll("[data-decision]").forEach(function (wrap) {
      var caret = wrap.querySelector("[data-dec-caret]");
      var pop = wrap.querySelector("[data-dec-pop]");
      var menu = wrap.querySelector("[data-dec-menu]");
      var comp = wrap.querySelector("[data-dec-composer]");
      if (!caret || !pop || !menu || !comp) return;
      var ta = comp.querySelector("textarea");
      var vInput = comp.querySelector("[name=verdict]");
      var titleEl = comp.querySelector("[data-dec-title]");
      var submitBtn = comp.querySelector("[data-dec-submit]");

      function closePop() {
        pop.hidden = true;
        menu.hidden = false;
        comp.hidden = true;
        caret.setAttribute("aria-expanded", "false");
      }

      caret.onclick = function (e) {
        e.stopPropagation();
        var open = pop.hidden;
        pop.hidden = !open;
        menu.hidden = false;
        comp.hidden = true;
        caret.setAttribute("aria-expanded", String(open));
      };

      wrap.querySelectorAll("[data-dec-note]").forEach(function (item) {
        item.onclick = function () {
          var verdict = item.dataset.decNote;
          vInput.value = verdict;
          titleEl.textContent = verdict === "approve" ? "Approve with note" : "Send back with note";
          submitBtn.textContent = verdict === "approve" ? "Approve" : "Send changes";
          menu.hidden = true;
          comp.hidden = false;
          ta.focus();
        };
      });

      var back = comp.querySelector("[data-dec-back]");
      if (back) back.onclick = function () { comp.hidden = true; menu.hidden = false; };

      comp.onsubmit = function (e) {
        if (!ta.value.trim()) {
          e.preventDefault();
          ta.focus();
        }
      };

      comp.onkeydown = function (e) {
        if (e.key === "Escape") {
          e.stopPropagation();
          if (!comp.hidden) { comp.hidden = true; menu.hidden = false; }
          else { closePop(); caret.focus(); }
        } else if (e.key === "Enter" && (e.metaKey || e.ctrlKey)) {
          e.preventDefault();
          comp.requestSubmit();
        }
      };
    });
  }
  document.addEventListener("click", function (e) {
    document.querySelectorAll("[data-decision]").forEach(function (wrap) {
      var pop = wrap.querySelector("[data-dec-pop]");
      var menu = wrap.querySelector("[data-dec-menu]");
      var comp = wrap.querySelector("[data-dec-composer]");
      var caret = wrap.querySelector("[data-dec-caret]");
      if (pop && !pop.hidden && !wrap.contains(e.target)) {
        pop.hidden = true;
        if (menu) menu.hidden = false;
        if (comp) comp.hidden = true;
        if (caret) caret.setAttribute("aria-expanded", "false");
      }
    });
  });
  wireDecisionControl();

  // The current heading is the last one whose top passed under the header.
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
    if (!spyHeads.length || diffActive) return;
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

  /* ------------------------------------- 9. Round-to-Round Diff Viewer */
  var diffBar = document.getElementById("a3t_diff-bar");
  var diffView = document.getElementById("a3t_diff-view");
  var docWrap = document.getElementById("a3t_doc-body-wrap");
  var diffToggle = document.getElementById("a3t_diff-toggle");
  var diffClose = document.getElementById("a3t_diff-close");
  var diffData = null, diffMode = "rendered", diffActive = false, hunkIdx = -1, diffSeq = 0, diffAbort = null;

  function renderDiffView() {
    if (!diffData || !diffView) return;
    diffView.innerHTML = diffMode === "raw" ? diffData.raw : diffData.rendered;
    document.querySelectorAll("[data-diff-mode]").forEach(function (b) {
      b.classList.toggle("on", b.dataset.diffMode === diffMode);
    });
    hunkIdx = -1;
  }

  function closeDiff() {
    ++diffSeq;
    if (diffAbort) { diffAbort.abort(); diffAbort = null; }
    var url = new URL(location.href);
    if (url.searchParams.has("revision")) {
      url.searchParams.delete("revision");
      history.replaceState(history.state, "", url);
    }
    diffActive = false;
    if (diffBar) diffBar.hidden = true;
    if (diffView) diffView.hidden = true;
    if (docWrap) docWrap.hidden = !!document.querySelector(".file-preview");
    var file = document.querySelector(".file-preview");
    if (file) file.hidden = false;
    if (diffToggle) diffToggle.setAttribute("aria-pressed", "false");
    layoutComments();
  }

  function openDiff(blob, roundLabel, revision) {
    if (!blob || !diffBar || !diffView) return;
    var mine = ++diffSeq;
    if (diffAbort) diffAbort.abort();
    diffAbort = "AbortController" in window ? new AbortController() : null;
    document.dispatchEvent(new Event("a3t-show-reader"));
    fetch(
      diffUrl + (revision ? "?revision=" : "?from=") + encodeURIComponent(blob) + "&mode=" + encodeURIComponent(diffMode),
      diffAbort ? { signal: diffAbort.signal } : undefined
    )
      .then(function (r) { if (!r.ok) throw new Error(); return r.json(); })
      .then(function (d) {
        if (mine !== diffSeq) return;
        diffAbort = null;
        diffData = d;
        diffActive = true;
        document.getElementById("a3t_diff-bar-title").textContent = revision ? "Changes since " + blob.slice(0, 8) : "Changes since Round " + roundLabel;
        document.getElementById("a3t_diff-bar-add").textContent = "+" + d.added;
        document.getElementById("a3t_diff-bar-del").textContent = "-" + d.removed;
        diffBar.hidden = false;
        diffView.hidden = false;
        if (docWrap) docWrap.hidden = true;
        var file = document.querySelector(".file-preview");
        if (file) file.hidden = true;
        if (diffToggle) diffToggle.setAttribute("aria-pressed", "true");
        renderDiffView();
        diffBar.scrollIntoView({ behavior: "smooth", block: "nearest" });
      })
      .catch(function (err) {
        if (mine !== diffSeq || (err && err.name === "AbortError")) return;
        diffAbort = null;
        toast("Could not load round diff");
      });
  }

  function stepDiffHunk(delta) {
    if (!diffActive || !diffView) return;
    var hunks = Array.from(diffView.querySelectorAll("[data-diff-hunk]"));
    if (!hunks.length) return;
    hunkIdx = (hunkIdx + delta + hunks.length) % hunks.length;
    hunks.forEach(function (h, i) { h.classList.toggle("is-focus", i === hunkIdx); });
    hunks[hunkIdx].scrollIntoView({ behavior: "smooth", block: "center" });
  }

  var revision = new URLSearchParams(location.search).get("revision");
  if (revision) openDiff(revision, "", true);
  if (diffToggle) {
    diffToggle.addEventListener("click", function () {
      if (diffActive) closeDiff();
      else openDiff(diffToggle.dataset.from, diffToggle.dataset.round);
    });
  }
  if (diffClose) diffClose.addEventListener("click", closeDiff);

  document.addEventListener("click", function (e) {
    var modeBtn = e.target.closest("[data-diff-mode]");
    if (modeBtn) { diffMode = modeBtn.dataset.diffMode; renderDiffView(); return; }
    var stepBtn = e.target.closest("[data-diff-step]");
    if (stepBtn) { stepDiffHunk(parseInt(stepBtn.dataset.diffStep, 10)); return; }
    var roundBtn = e.target.closest("[data-diff-blob]");
    if (roundBtn) {
      openDiff(roundBtn.dataset.diffBlob, roundBtn.dataset.diffRound);
    }
  });

  /* ------------------------------------ 10. Quiet Live Revision Poller */
  var revBanner = document.getElementById("a3t_rev-banner");
  if (revBanner && window.fetch) {
    revBanner.addEventListener("click", function () { location.reload(); });
    var pollTimer = setInterval(function () {
      if (document.visibilityState !== "visible" || inFlightMutations > 0) return;
      var pollMutation = mutationSeq;
      fetch(revUrl)
        .then(function (r) {
          if (r.status === 404) { clearInterval(pollTimer); return null; }
          return r.ok ? r.json() : null;
        })
        .then(function (d) {
          if (!d || inFlightMutations > 0 || pollMutation !== mutationSeq) return;
          var knownBlob = doc.dataset.blob || "";
          var knownRounds = parseInt(doc.dataset.rounds || "0", 10);
          var knownOpen = parseInt(doc.dataset.open || "0", 10);
          var knownSent = doc.dataset.sent === "true";
          if (
            (knownBlob && d.blob && d.blob !== knownBlob) ||
            d.round_count !== knownRounds ||
            d.open !== knownOpen ||
            Boolean(d.sent) !== knownSent
          ) {
            revBanner.hidden = false;
          }
        })
        .catch(function () {});
    }, 10000);
  }

  /* -------------------------------------------- 11. Keyboard Shortcuts */
  var scDlg = document.getElementById("a3t_shortcuts-dlg");
  if (scDlg) {
    scDlg.addEventListener("click", function (e) {
      if (e.target === scDlg || e.target.closest("[data-sc-close]")) scDlg.close();
    });
  }

  var threadCursor = -1;
  function stepOpenThread(delta) {
    var openThreads = readThreadsFromDOM().filter(function (t) { return t.open; });
    if (!openThreads.length) { toast("No open comments"); return; }
    threadCursor = (threadCursor + delta + openThreads.length) % openThreads.length;
    var t = openThreads[threadCursor];
    focusThread(t.id, true);
    if (!doc.querySelector("mark.hl[data-thread-id=\"" + t.id + "\"]")) {
      var el = document.getElementById(t.id);
      if (el) el.scrollIntoView({ behavior: "smooth", block: "center" });
    }
  }

  document.addEventListener("keydown", function (e) {
    if (e.metaKey || e.ctrlKey || e.altKey) return;
    if (isEditable(e.target)) return;

    if (e.key === "]") { e.preventDefault(); stepOpenThread(1); }
    else if (e.key === "[") { e.preventDefault(); stepOpenThread(-1); }
    else if (e.key === "n" && diffActive) { e.preventDefault(); stepDiffHunk(1); }
    else if (e.key === "N" && diffActive) { e.preventDefault(); stepDiffHunk(-1); }
    else if (e.key === "c") {
      var sel = selectedRange();
      if (sel) {
        e.preventDefault();
        openCommentCard({ text: sel.text, rect: sel.rect, anchor: captureAnchor(sel.range, sel.text), intent: "" });
      }
    } else if (e.key === "t") {
      if (tocBars.length) {
        e.preventDefault();
        if (diffActive) closeDiff();
        document.dispatchEvent(new Event("a3t-show-reader"));
        (tocBars.find(b => b.classList.contains("is-here")) || tocBars[0]).focus();
      }
    } else if (e.key === "d") {
      if (diffActive) { e.preventDefault(); closeDiff(); }
      else if (diffToggle) { e.preventDefault(); diffToggle.click(); }
    } else if (e.key === "h") {
      var tr = document.getElementById("a3t_toggle-resolved");
      if (tr) { e.preventDefault(); tr.click(); }
    } else if (e.key === "?") {
      if (scDlg && scDlg.showModal) { e.preventDefault(); if (scDlg.open) scDlg.close(); else scDlg.showModal(); }
    } else if (e.key === "Escape") {
      if (layerOpen()) return;
      if (card) closeCard();
      else if (bar && !bar.hidden) bar.hidden = true;
      else if (diffActive) closeDiff();
    }
  });

  // Initial pass after paint.
  applyHighlightsAndMargin();
  window.addEventListener("load", schedulePlace);
  if (location.hash && location.hash.startsWith("#c-")) {
    var hashId = location.hash.slice(1);
    setExpanded(document.getElementById(hashId), true);
    layoutComments();
    focusThread(hashId, false);
    var hashEl = document.getElementById(hashId);
    if (hashEl) hashEl.scrollIntoView({ block: "center" });
  }
}());
