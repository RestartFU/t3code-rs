import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "playwright";

const [base, credential, shellPath, outDir, title] = process.argv.slice(2);

const findThread = (value) => {
  if (Array.isArray(value)) {
    for (const item of value) {
      const found = findThread(item);
      if (found) return found;
    }
  } else if (value && typeof value === "object") {
    if (value.title === title && typeof value.projectId === "string") return value;
    for (const item of Object.values(value)) {
      const found = findThread(item);
      if (found) return found;
    }
  }
  return null;
};

const thread = findThread(JSON.parse(readFileSync(shellPath, "utf8")));
const descriptor = await (await fetch(new URL("/.well-known/t3/environment", base))).json();
const browser = await chromium.launch({ args: ["--force-device-scale-factor=2"] });
const context = await browser.newContext({
  viewport: { width: 1100, height: 780 },
  deviceScaleFactor: 2,
  colorScheme: "dark",
});
const page = await context.newPage();
await page.goto(`${base}/pair#token=${encodeURIComponent(credential)}`, { waitUntil: "commit" });
await page.waitForURL((url) => !url.pathname.startsWith("/pair"), { timeout: 30_000 });
await page.goto(`${base}/${descriptor.environmentId}/${thread.id}`, { waitUntil: "commit" });
try {
  await page.getByText(title).first().waitFor({ timeout: 60_000 });
} catch (error) {
  await page.screenshot({ path: `${outDir}/upstream-failed.png` });
  throw error;
}
for (const scheme of ["dark", "light"]) {
  await page.emulateMedia({ colorScheme: scheme });
  await page.waitForTimeout(1500);
  await page.screenshot({ path: `${outDir}/upstream-${scheme}.png` });
  const dump = await page.evaluate(() => {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = 1;
    const context = canvas.getContext("2d", { willReadFrequently: true });
    const resolve = (value) => {
      context.clearRect(0, 0, 1, 1);
      context.fillStyle = "#010203";
      context.fillStyle = value;
      if (context.fillStyle === "#010203" && value.trim() !== "#010203") return null;
      context.fillRect(0, 0, 1, 1);
      const [r, g, b, a] = context.getImageData(0, 0, 1, 1).data;
      return [r, g, b, Math.round((a / 255) * 1000) / 1000];
    };
    const probe = document.createElement("div");
    document.body.appendChild(probe);
    const tokens = {};
    const root = getComputedStyle(document.documentElement);
    for (const name of root) {
      if (!name.startsWith("--")) continue;
      probe.style.color = "";
      probe.style.color = `var(${name})`;
      const computed = getComputedStyle(probe).color;
      if (!probe.style.color) continue;
      const color = resolve(computed);
      if (color) tokens[name] = color;
    }
    probe.remove();
    const elements = [];
    for (const element of document.querySelectorAll("body *")) {
      const rect = element.getBoundingClientRect();
      if (rect.width === 0 || rect.height === 0) continue;
      if (rect.bottom < 0 || rect.top > innerHeight || rect.right < 0 || rect.left > innerWidth) continue;
      const style = getComputedStyle(element);
      if (style.visibility === "hidden" || style.display === "none" || Number(style.opacity) === 0) continue;
      const text = [...element.childNodes]
        .filter((node) => node.nodeType === Node.TEXT_NODE)
        .map((node) => node.textContent.trim())
        .join(" ")
        .trim();
      const background = resolve(style.backgroundColor);
      const isSvg = element.tagName.toLowerCase() === "svg";
      if (!text && !isSvg && (!background || background[3] === 0) && style.borderTopWidth === "0px") continue;
      elements.push({
        tag: element.tagName.toLowerCase(),
        text,
        slot: element.getAttribute("data-slot"),
        className: typeof element.className === "string" ? element.className.slice(0, 160) : "",
        rect: [rect.x, rect.y, rect.width, rect.height].map((v) => Math.round(v * 100) / 100),
        fontSize: style.fontSize,
        fontWeight: style.fontWeight,
        lineHeight: style.lineHeight,
        letterSpacing: style.letterSpacing,
        fontFamily: style.fontFamily.slice(0, 60),
        color: resolve(style.color),
        background,
        border: style.borderTopWidth === "0px" ? null : [style.borderTopWidth, resolve(style.borderTopColor)],
        radius: style.borderTopLeftRadius,
        opacity: style.opacity,
        stroke: isSvg ? style.strokeWidth : undefined,
      });
    }
    return { tokens, elements };
  });
  writeFileSync(`${outDir}/upstream-${scheme}.json`, JSON.stringify(dump, null, 1));
}
const grain = await context.newPage();
const grainVar = await page.evaluate(() =>
  getComputedStyle(document.documentElement).getPropertyValue("--surface-grain").trim(),
);
await grain.setContent(
  `<html style="background:transparent"><body style="margin:0;background:transparent"><div id="tile" style="width:256px;height:256px;background-image:${grainVar.replaceAll('"', "&quot;")};background-size:256px 256px"></div></body></html>`,
);
await grain.locator("#tile").screenshot({ path: `${outDir}/grain.png`, omitBackground: true });
await browser.close();
