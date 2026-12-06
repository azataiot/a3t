const { chromium } = require("playwright");
const { readFileSync, writeFileSync } = require("node:fs");
const assert = require("node:assert/strict");

async function check() {
  const [url, file] = process.argv.slice(2);
  const browser = await chromium.launch({ channel: process.env.CHROME_CHANNEL || "chrome" });
  try {
    const page = await browser.newPage();
    await page.goto(url);
    const card = key => page.locator('[data-question="' + key + '"]');
    await card("later").locator("[value=No]").check();
    await card("later").locator(".q-note").fill("Pending confirmation");
    const source = readFileSync(file, "utf8");
    const inserted = ":::question key=added mode=boolean\nAdd a check?\n- [ ] Yes (Recommended)\n- [ ] No\n:::\n\n";
    writeFileSync(file, source.replace(":::question key=later", inserted + ":::question key=later"));
    await card("first").locator("[value=Yes]").check();
    await card("first").locator(".q-save").click();
    await page.waitForFunction(() => document.activeElement.dataset.question === "added", { }, { timeout: 5000 });
    assert.equal(await card("first").locator("summary").isVisible(), true);
    assert.equal(await card("later").locator("[value=No]").isChecked(), true);
    assert.equal(await card("later").locator(".q-note").inputValue(), "Pending confirmation");
    assert.match(await page.locator("#a3t_review-questions").innerText(), /2 open/);
  } finally {
    await browser.close();
  }
}

check().catch(error => { console.error(error); process.exitCode = 1; });
