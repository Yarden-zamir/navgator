// Make the pictures of the website from the demo itself.
//
//   scripts/build-site.sh
//   npm install --prefix <folder> playwright-core
//   node scripts/site-shots.mjs <folder>
//   scripts/build-site.sh --page
//
// Needs Google Chrome, which stays hidden, and cwebp.
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { serve } from "./site-serve.mjs";

const { chromium } = createRequire(resolve(process.argv[2] ?? ".", "x.js"))("playwright-core");
const site = fileURLToPath(new URL("../site/", import.meta.url));
const out = join(site, "shots");
const work = mkdtempSync(join(tmpdir(), "navgator-shots-"));
mkdirSync(out, { recursive: true });

const server = await serve();
const at = `${server.address}demo/`;

// The scale belongs to the browser: an emulated one draws the app too large.
const browser = await chromium.launch({
  channel: "chrome",
  args: ["--enable-unsafe-webgpu", "--enable-gpu", "--use-angle=metal", "--force-device-scale-factor=2"],
});

async function shoot(name, size, query, steps, clip) {
  const context = await browser.newContext({ viewport: null });
  const page = await context.newPage();
  // Bounds belong to the window, whose bars take a part of them.
  const cdp = await context.newCDPSession(page);
  const { windowId } = await cdp.send("Browser.getWindowForTarget");
  const bounds = (width, height) => cdp.send("Browser.setWindowBounds", { windowId, bounds: { width, height } });
  await bounds(size.width, size.height);
  const [width, height] = await page.evaluate(() => [innerWidth, innerHeight]);
  await bounds(2 * size.width - width, 2 * size.height - height);
  await page.waitForFunction(({ width, height }) => innerWidth === width && innerHeight === height, size);
  await page.goto(at + query);
  await page.waitForFunction(() => performance.getEntriesByName("shown").length, null, { timeout: 30_000 });
  await page.waitForTimeout(1600);
  await steps?.(page);
  const png = join(work, `${name}.png`);
  await page.screenshot({ path: png, clip });
  execFileSync("cwebp", ["-quiet", "-q", "82", "-m", "6", png, "-o", join(out, `${name}.webp`)]);
  await context.close();
}

const wide = { width: 1200, height: 750 };
const jobs = [];
for (const theme of ["neo-brutalism", "quiet", "console", "catppuccin", "tokyo-night"]) {
  for (const mode of ["light", "dark"]) {
    const look = `?theme=${theme}&mode=${mode}`;
    jobs.push(() => shoot(`${theme}-${mode}`, wide, look));
    jobs.push(() => shoot(`${theme}-${mode}-phone`, { width: 500, height: 718 }, look));
  }
}
for (const mode of ["light", "dark"]) {
  const look = `?theme=neo-brutalism&mode=${mode}`;
  jobs.push(() =>
    shoot(`held-${mode}`, { width: 760, height: 480 }, look, async (page) => {
      await page.keyboard.down("Meta");
      await page.waitForTimeout(700);
    }, { x: 0, y: 150, width: 760, height: 330 }));
  jobs.push(() =>
    shoot(`previews-${mode}`, { width: 900, height: 560 }, `${look}&search=lantern`));
  jobs.push(() =>
    shoot(`servers-${mode}`, { width: 900, height: 560 }, look, async (page) => {
      await page.evaluate(() => window.navgator.show("servers"));
      await page.waitForTimeout(500);
      await page.keyboard.press("Meta+Shift+ArrowRight");
      for (const _ of [1, 2]) await page.keyboard.press("ArrowDown");
      await page.waitForTimeout(900);
    }));
}

try {
  const run = async () => {
    for (let job = jobs.shift(); job; job = jobs.shift()) await job();
  };
  await Promise.all([run(), run(), run()]);
} finally {
  await browser.close();
  server.close();
  rmSync(work, { recursive: true });
}
