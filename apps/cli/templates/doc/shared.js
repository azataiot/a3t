export var WIDE_BP = 1180;

export function isEditable(el) {
  if (!el || el.nodeType !== 1) return false;
  var tag = el.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable;
}

export function normWS(s) {
  return String(s || "").replace(/\s+/g, " ").trim();
}

export function parseHtml(t) {
  return new DOMParser().parseFromString(t, "text/html");
}

// An open modal dialog or popover takes Escape itself, so one press
// closes only the topmost control.
export function layerOpen() {
  if (document.querySelector("dialog[open]")) return true;
  try { return !!document.querySelector(":popover-open"); } catch (_) { return false; }
}

export function placeFloating(el, rect, under, centre) {
  var w = el.offsetWidth, h = el.offsetHeight, view = document.documentElement.clientWidth;
  var x = rect.left + scrollX + (centre ? rect.width / 2 - w / 2 : 0);
  var y = under ? rect.bottom + scrollY + 8 : rect.top + scrollY - h - 8;
  if (!under && y < scrollY + 60) y = rect.bottom + scrollY + 8;
  el.style.left = Math.max(scrollX + 8, Math.min(x, scrollX + view - w - 8)) + "px";
  el.style.top = Math.max(scrollY + 8, y) + "px";
}

export function makeCommentId() {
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
