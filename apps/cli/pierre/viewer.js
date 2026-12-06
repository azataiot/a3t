import { FileDiff, parsePatchFiles } from "@pierre/diffs";

function enhance(block) {
  const raw = block.querySelector("pre");
  const files = parsePatchFiles(raw.textContent, { throwOnError: true }).flatMap(patch => patch.files);
  if (!files.length) return;
  const view = document.createElement("div");
  view.className = "patch-view";
  const controls = document.createElement("div");
  controls.className = "patch-controls";
  controls.setAttribute("role", "group");
  controls.setAttribute("aria-label", "Patch layout");
  const options = { diffStyle: "unified", theme: "pierre-light", themeType: "light", overflow: "wrap", disableErrorHandling: true };
  const instances = [];
  const buttons = new Map();
  let layout;
  function show(mode) {
    raw.hidden = mode !== "raw";
    view.hidden = mode === "raw";
    for (const [name, button] of buttons) button.setAttribute("aria-pressed", String(mode === name));
    if (mode !== "raw" && layout !== mode) {
      for (const instance of instances) {
        instance.setOptions({ ...options, diffStyle: mode });
        instance.rerender();
      }
    }
    layout = mode;
    window.dispatchEvent(new Event("resize"));
  }
  for (const mode of ["unified", "split", "raw"]) {
    const button = document.createElement("button");
    button.type = "button";
    button.dataset.patchMode = mode;
    button.textContent = mode[0].toUpperCase() + mode.slice(1);
    button.addEventListener("click", () => show(mode));
    controls.append(button);
    buttons.set(mode, button);
  }
  try {
    for (const file of files) {
      const instance = new FileDiff(options);
      instances.push(instance);
      instance.render({ fileDiff: file, containerWrapper: view });
    }
    raw.after(view);
    block.querySelector(".code-copy").before(controls);
    layout = "unified";
    show(location.hash.startsWith("#c-") && raw.querySelector("mark") ? "raw" : "unified");
    const observer = new ResizeObserver(() => {
      const split = buttons.get("split");
      split.hidden = block.clientWidth < 680;
      if (split.hidden && layout === "split") show("unified");
    });
    observer.observe(block);
  } catch (error) {
    instances.forEach(instance => instance.cleanUp());
    view.remove();
    controls.remove();
    raw.hidden = false;
    throw error;
  }
}

for (const block of document.querySelectorAll("[data-pierre-patch]")) {
  try {
    enhance(block);
  } catch {
    // A partial patch stays readable in the server-rendered fence.
  }
}
