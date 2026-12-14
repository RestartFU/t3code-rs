import { readFileSync } from "node:fs";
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
const browser = await chromium.launch();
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
}
await browser.close();
