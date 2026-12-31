// Use the website as a visitor does, in a hidden browser.
//
//   scripts/build-site.sh
//   npm install --prefix <folder> playwright-core
//   node scripts/site-check.mjs <folder> [folder for screenshots]
//
// NO_GPU=1 draws without the GPU, as site.yml does at GitHub.
import assert from "node:assert/strict";
import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { serve } from "./site-serve.mjs";

const { chromium } = createRequire(resolve(process.argv[2] ?? ".", "x.js"))("playwright-core");
const shots = process.argv[3];
if (shots) mkdirSync(shots, { recursive: true });
// SITE=https://... checks a page that is online.
const online = process.env.SITE && new URL("/", process.env.SITE).href;
const server = online ? { address: online, close() {} } : await serve();
// A Linux runner has no GPU, so Chrome draws WebGL by itself there. That is slow.
const gpu = process.platform === "darwin" && !process.env.NO_GPU;
const load = { timeout: gpu ? 40_000 : 120_000 };
const browser = await chromium.launch({
  channel: "chrome",
  args: gpu
    ? ["--enable-unsafe-webgpu", "--enable-gpu", "--use-angle=metal"]
    : ["--disable-gpu", "--use-angle=swiftshader", "--enable-unsafe-swiftshader"],
});

async function visit(name, options, steps) {
  const context = await browser.newContext({ viewport: { width: 1360, height: 900 }, ...options });
  const page = await context.newPage();
  const wrong = [];
  page.on("pageerror", (error) => wrong.push(String(error)));
  page.on("console", (line) => line.type() === "error" && wrong.push(line.text()));
  page.on("request", (ask) => {
    if (!ask.url().startsWith(server.address) && !/^(data|blob):/.test(ask.url())) wrong.push(`asks ${ask.url()}`);
  });
  const shot = async (what, whole = false) => {
    if (!shots) return;
    // Pictures below the fold load when they come near.
    if (whole) await page.evaluate(() => {
      for (const img of document.images) img.loading = "eager";
      return Promise.all([...document.images].map((img) => img.decode()));
    });
    await page.screenshot({ path: join(shots, `${name}-${what}.png`), fullPage: whole });
  };
  try {
    await page.goto(server.address);
    await steps(page, shot);
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    assert(wide <= 0, `the page is ${wide} pixels too wide`);
    assert.deepEqual(wrong, []);
    console.log(`ok    ${name}`);
  } catch (error) {
    process.exitCode = 1;
    await shot("failed");
    console.log(`FAIL  ${name}: ${error.stack}\n${wrong.join("\n")}`);
  } finally {
    await context.close();
  }
}

const started = (page) => page.waitForSelector("#sets:not([hidden])", load);
const demo = (page, run) => page.frames()[1].evaluate(run);
const config = (page) => demo(page, () => window.navgator.config());
const settle = (page) => page.waitForTimeout(700);
/** Without a GPU, an answer can take longer than `settle` waits. */
async function soon(look) {
  for (let left = 40; ; left--) {
    try {
      return await look();
    } catch (error) {
      if (!left) throw error;
      await new Promise((done) => setTimeout(done, 250));
    }
  }
}

const checks = [
  ["desktop", {}, async (page, shot) => {
    assert.equal(await page.locator("iframe").count(), 0, "nothing loads before a click");
    await shot("whole", true);
    await page.click("#start");
    await started(page);
    await page.waitForTimeout(1500);
    await page.keyboard.type("lantern");
    const site = page.frameLocator("#demo iframe").locator('iframe[title="https://lantern.example"]');
    await site.waitFor({ state: "visible" });
    await settle(page);
    await shot("search");
    await page.keyboard.press("Meta+k");
    await site.waitFor({ state: "hidden" });
    await settle(page);
    await shot("actions");
    await page.keyboard.press("Escape");
    await site.waitFor({ state: "visible" });
    // Esc in the website goes back to the list.
    await site.contentFrame().locator("li").first().click();
    assert.match(await site.contentFrame().locator("#left").textContent(), /^3 lanterns/);
    await page.keyboard.press("Escape");
    // The first Esc empties the search, the second one leaves.
    await page.keyboard.press("Escape");
    await settle(page);
    await page.keyboard.press("Escape");
    await settle(page);
    await soon(async () => assert.equal(await page.evaluate(() => document.activeElement.id), "leave"));
  }],
  ["themes", {}, async (page, shot) => {
    const canvas = () => page.evaluate(() => getComputedStyle(document.body).backgroundColor);
    const before = await canvas();
    await page.click("label[for=theme-tokyo-night]");
    assert.notEqual(await canvas(), before);
    await page.click("#start");
    await started(page);
    assert.match(await config(page), /theme = "tokyo-night"/, "the demo starts in the theme of the page");
    await page.click("label[for=mode-dark]");
    await page.click("label[for=theme-console]");
    await settle(page);
    await soon(async () => assert.match(await config(page), /theme = "console"[^[]*mode = "dark"/));
    await shot("console");
    // And the other way round.
    await page.click("#config summary");
    await page.fill("#toml", (await config(page)).replace('"console"', '"catppuccin"'));
    await settle(page);
    await soon(async () => assert(await page.isChecked("#theme-catppuccin")));
    await page.fill("#toml", "[look");
    await settle(page);
    await soon(async () => assert.match(await page.textContent("#wrong"), /mistake/));
    await shot("mistake");
  }],
  ["look while it loads", {}, async (page) => {
    let go;
    const chosen = new Promise((then) => (go = then));
    await page.route("**/*.wasm.gz", async (route) => (await chosen, route.continue()));
    await page.click("label[for=theme-quiet]");
    await page.click("#start");
    await page.waitForSelector("#demo iframe");
    await page.click("label[for=theme-console]");
    await page.click("label[for=mode-dark]");
    go();
    await started(page);
    await settle(page);
    await soon(async () => assert.match(await config(page), /theme = "console"[^[]*mode = "dark"/));
    assert(await page.isChecked("#theme-console") && await page.isChecked("#mode-dark"));
  }],
  ["eyes", {}, async (page, shot) => {
    const look = () => page.evaluate(() => {
      const { style, classList } = document.querySelector(".eyes");
      return { x: parseFloat(style.getPropertyValue("--x")), is: [...classList] };
    });
    const box = await page.locator(".eyes").boundingBox();
    const [x, y] = [box.x + box.width / 2, box.y + box.height / 2];
    await page.mouse.move(x + 500, y);
    assert((await look()).x > 5);
    await page.focus("#leave, .hero .btn");
    await page.mouse.move(Math.max(x - 500, 1), y);
    assert((await look()).x < 0);
    await page.mouse.move(x, y);
    for (let click = 0; click < 5; click++) await page.mouse.click(x, y);
    assert((await look()).is.includes("dizzy"));
    await shot("dizzy");
    await page.waitForTimeout(1800);
    assert(!(await look()).is.includes("dizzy"));
  }],
  ["examples", { colorScheme: "dark" }, async (page, shot) => {
    await page.click("#servers .needs");
    await started(page);
    await page.waitForTimeout(1500);
    await soon(async () => assert.match(await config(page), /plugin = "fleet"/));
    await shot("servers");
    await page.click('td [data-search="#maps"]');
    await settle(page);
    await soon(async () => assert.match(await config(page), /plugin = "folders"/, "a search for projects brings them back"));
    await shot("rule");
  }],
  ["dark", { colorScheme: "dark" }, (_, shot) => shot("whole", true)],
  ["phone", { viewport: { width: 390, height: 844 }, hasTouch: true }, async (page, shot) => {
    await shot("whole", true);
    await page.click("#start");
    await page.waitForFunction(() => performance.getEntriesByName("shown").length, null, load);
    await page.waitForTimeout(1500);
    await shot("demo");
    await page.goBack();
    await page.click("#servers .needs");
    await page.waitForFunction(() => window.navgator?.config().includes('plugin = "fleet"'), null, load);
  }],
  ["phone-dark", { viewport: { width: 390, height: 844 }, colorScheme: "dark" }, (_, shot) => shot("whole", true)],
  ["no-script", { javaScriptEnabled: false }, async (page, shot) => {
    assert.equal(await page.locator("button:visible").count(), 0, "only what works shows");
    await page.click("label[for=theme-quiet]");
    await shot("quiet");
  }],
];

try {
  const run = async () => {
    for (let check = checks.shift(); check; check = checks.shift()) await visit(...check);
  };
  await Promise.all(gpu ? [run(), run(), run()] : [run()]);
} finally {
  await browser.close();
  server.close();
}
