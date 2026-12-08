(function () {
  var dlg = document.getElementById("a3t_find"), input = document.getElementById("a3t_find-q"), list = document.getElementById("a3t_find-list");
  if (!dlg || !dlg.showModal || !window.fetch) return;
  var timer = 0, seq = 0, active = -1, items = [];
  function el(tag, cls, text) { var e = document.createElement(tag); if (cls) e.className = cls; if (text) e.textContent = text; return e; }
  function show() { if (!dlg.open) dlg.showModal(); input.focus(); input.select(); }
  function pick(i) {
    active = i;
    items.forEach(function (li, j) { li.setAttribute("aria-selected", String(j === i)); });
    if (items[i]) { input.setAttribute("aria-activedescendant", items[i].id); items[i].scrollIntoView({ block: "nearest" }); }
    else input.removeAttribute("aria-activedescendant");
  }
  function note(text) { list.textContent = ""; items = []; pick(-1); if (text) list.appendChild(el("li", "find-none", text)); }
  function draw(hits) {
    if (!hits.length) return note("No matches");
    list.textContent = "";
    items = hits.map(function (h, i) {
      var li = el("li"), a = el("a", "find-hit"), main = el("span", "find-main"), meta = el("span", "find-meta"), snip = el("span", "snippet");
      li.id = "find-" + i; li.setAttribute("role", "option");
      a.href = h.url; a.tabIndex = -1;
      a.appendChild(el("span", "kind sm " + h.kind_class, h.kind_letter));
      var title = el("span", "find-title", h.title);
      title.dir = "auto";
      main.appendChild(title);
      meta.appendChild(el("span", "", h.place));
      if (h.status) meta.appendChild(el("span", "dot-sep", h.status));
      main.appendChild(meta);
      snip.dir = "auto";
      h.snippet.forEach(function (s) { snip.appendChild(s.matched ? el("mark", "", s.text) : document.createTextNode(s.text)); });
      if (h.snippet.length) main.appendChild(snip);
      a.appendChild(main); li.appendChild(a); list.appendChild(li);
      li.addEventListener("mousemove", function () { if (active !== i) pick(i); });
      return li;
    });
    pick(0);
  }
  function run() {
    var q = input.value.trim(), mine = ++seq;
    if (!q) return note("");
    fetch("/search/results?q=" + encodeURIComponent(q))
      .then(function (r) { if (!r.ok) throw new Error(); return r.json(); })
      .then(function (d) { if (mine === seq) draw(d.hits); })
      .catch(function () { if (mine === seq) note("Search failed. Try again."); });
  }
  function go(e) {
    var a = items[active] && items[active].querySelector("a"), q = input.value.trim();
    var url = a ? a.href : q ? "/search?q=" + encodeURIComponent(q) : null;
    if (!url) return;
    if (e.metaKey || e.ctrlKey) window.open(url, "_blank"); else location.href = url;
  }
  function stale() { seq++; pick(-1); items = []; }
  input.addEventListener("input", function () { clearTimeout(timer); stale(); timer = setTimeout(run, 150); });
  input.addEventListener("keydown", function (e) {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      if (items.length) pick((active + (e.key === "ArrowDown" ? 1 : -1) + items.length) % items.length);
    } else if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); go(e); }
    else if (e.key === "Escape") { e.preventDefault(); dlg.close(); }
  });
  dlg.addEventListener("click", function (e) { if (e.target === dlg) dlg.close(); });
  document.addEventListener("keydown", function (e) {
    if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "k") { e.preventDefault(); if (dlg.open) dlg.close(); else show(); }
  });
  document.querySelectorAll("[data-find]").forEach(function (b) {
    b.addEventListener("click", function (e) { e.preventDefault(); show(); });
    if (b.tagName === "INPUT") b.addEventListener("input", function () {
      input.value = b.value; b.value = ""; stale(); show(); run();
    });
  });
}());

(function () {
  function toast(msg) {
    var t = document.getElementById("a3t_toast");
    if (!t) {
      t = document.createElement("div");
      t.id = "a3t_toast";
      t.className = "a3t-toast";
      t.setAttribute("role", "status");
      document.body.appendChild(t);
    }
    t.textContent = msg;
    t.classList.add("on");
    clearTimeout(t._tm);
    t._tm = setTimeout(function () { t.classList.remove("on"); }, 1800);
  }
  // `done` runs only after the text is on the clipboard. `failed` replaces
  // the failure toast.
  function copyText(text, label, done, failed) {
    function fail() { if (failed) failed(); else toast("Copy failed"); }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        toast(label || "Copied");
        if (done) done();
      }, fail);
    } else {
      fail();
    }
  }
  window.a3t = { toast: toast, copyText: copyText };

  var btn = document.getElementById("a3t_agent-prompt"), tpl = document.getElementById("a3t_agent-prompt-text");
  var dlg = document.getElementById("a3t_agent-prompt-dlg"), area = document.getElementById("a3t_agent-prompt-area");
  if (!btn || !tpl) return;
  function show(text) {
    if (!dlg || !dlg.showModal) return toast("Copy failed");
    area.value = text;
    dlg.showModal();
    area.focus();
    area.select();
  }
  btn.addEventListener("click", function () {
    var text = tpl.content.textContent;
    copyText(text, "Agent prompt copied", null, function () { show(text); });
  });
  if (dlg) {
    document.getElementById("a3t_agent-prompt-close").addEventListener("click", function () { dlg.close(); });
    dlg.addEventListener("close", function () { btn.focus(); });
  }
}());

(function () {
  var list = document.getElementById("needs-list");
  if (!list) return;
  document.querySelectorAll("[data-needs-filter]").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var mode = btn.dataset.needsFilter;
      document.querySelectorAll("[data-needs-filter]").forEach(function (b) {
        var on = b === btn;
        b.classList.toggle("on", on);
        b.setAttribute("aria-selected", String(on));
      });
      list.querySelectorAll("li").forEach(function (li) {
        li.hidden = mode !== "all" && li.dataset.reason !== mode;
      });
    });
  });
}());
