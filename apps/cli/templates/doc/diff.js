export function initDiff(diffUrl, toast, onLayout) {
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
    onLayout();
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

  return {
    isActive: function () { return diffActive; },
    closeDiff: closeDiff,
    stepDiffHunk: stepDiffHunk,
    diffToggle: diffToggle
  };
}
