import { parseHtml } from "./shared.js";

export function syncQuestionCards(doc, page, submitted) {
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

export function initQuestions(doc, deps) {
  var toast = deps.toast;
  var mutations = deps.mutations;
  var swapDocSections = deps.swapDocSections;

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
    mutations.inFlightMutations++;
    mutations.mutationSeq++;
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
      ++mutations.reads;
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
      mutations.inFlightMutations = Math.max(0, mutations.inFlightMutations - 1);
      savingQuestion = false;
      doc.querySelectorAll(".q-save").forEach(function (save) { save.disabled = false; });
    }
  });
}
