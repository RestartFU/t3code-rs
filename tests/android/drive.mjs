import { execFileSync, spawn } from "node:child_process";
import { mkdirSync, openSync, writeFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const [upstream, client, apk, work, out] = process.argv.slice(2);
const PORT = 3904;
const PACKAGE = "com.restartfu.t3coders";
const THREAD = "Serve the reconnect handshake in Rust";
const home = `${work}/server-home`;
mkdirSync(home, { recursive: true });

const run = (file, args, options = {}) =>
  execFileSync(file, args, { encoding: "utf8", maxBuffer: 64 << 20, ...options });
const adb = (...args) => run("adb", args);

async function until(what, seconds, probe) {
  const deadline = Date.now() + seconds * 1000;
  for (;;) {
    const value = await probe();
    if (value) return value;
    if (Date.now() > deadline) throw new Error(`timed out after ${seconds}s waiting for ${what}`);
    await sleep(250);
  }
}

async function startServer() {
  const log = openSync(`${out}/server.log`, "a");
  const server = spawn(
    upstream,
    ["serve", "--host", "127.0.0.1", "--port", String(PORT), "--base-dir", home, "--no-browser"],
    { stdio: ["ignore", log, log] },
  );
  await until("the upstream server", 120, () =>
    fetch(`http://127.0.0.1:${PORT}/.well-known/t3/environment`).then((r) => r.ok, () => false),
  );
  return server;
}

const stopped = (server) =>
  new Promise((resolve) => {
    server.once("exit", resolve);
    server.kill("SIGTERM");
  });

const credential = () =>
  JSON.parse(run(upstream, ["auth", "pairing", "create", "--base-dir", home, "--json"])).credential;

function nodes() {
  let xml;
  try {
    xml = run("adb", ["exec-out", "uiautomator", "dump", "/dev/tty"], { stdio: ["ignore", "pipe", "ignore"] });
  } catch {
    return [];
  }
  return [...xml.matchAll(/<node [^>]*>/g)].map(([tag]) => {
    const attribute = (name) =>
      (tag.match(new RegExp(` ${name}="([^"]*)"`))?.[1] ?? "").replaceAll("&amp;", "&").replaceAll("&quot;", '"');
    const [left, top, right, bottom] = attribute("bounds").match(/\d+/g).map(Number);
    return {
      text: attribute("text"),
      description: attribute("content-desc"),
      x: Math.round((left + right) / 2),
      y: Math.round((top + bottom) / 2),
    };
  });
}

const seen = (label) => nodes().find((node) => node.text === label || node.description === label);
const find = (label, seconds = 30) => until(`"${label}" on screen`, seconds, () => seen(label));

async function tap(label) {
  const { x, y } = await find(label);
  adb("shell", "input", "tap", String(x), String(y));
}

async function type(label, text) {
  await tap(label);
  await sleep(500);
  adb("shell", "input", "text", text.replaceAll(" ", "%s"));
}

function shoot(name) {
  writeFileSync(`${out}/${name}.png`, execFileSync("adb", ["exec-out", "screencap", "-p"], { maxBuffer: 64 << 20 }));
}

async function step(name, action) {
  const started = Date.now();
  await action();
  console.log(`ok  ${name} (${((Date.now() - started) / 1000).toFixed(1)} s)`);
}

const launch = () => adb("shell", "am", "start", "-W", "-n", `${PACKAGE}/.MainActivity`);

let server = await startServer();
try {
  run(client, ["seed", `http://127.0.0.1:${PORT}`, credential(), `${work}/workspaces`, `${work}/shell.json`]);
  adb("logcat", "-c");
  adb("install", "-r", apk);

  await step("first launch shows the welcome screen", async () => {
    launch();
    await find("Add environment", 60);
    shoot("1-welcome");
  });
  await step("pairing lists the server's threads", async () => {
    await tap("Add environment");
    await type("Address", `10.0.2.2:${PORT}`);
    await type("Code", credential());
    shoot("2-pair");
    adb("shell", "input", "keyevent", "KEYCODE_ENTER");
    await find(THREAD, 60);
    shoot("3-home");
  });
  await step("a thread opens and takes a message", async () => {
    await tap(THREAD);
    await find("No messages yet");
    await type("Message", "hello from the phone");
    await tap("Send message");
    await find("hello from the phone");
    adb("shell", "input", "keyevent", "KEYCODE_BACK");
    await sleep(1500);
    shoot("4-thread");
  });
  await step("a new thread starts from its first message", async () => {
    if (!seen("New thread")) await tap("Navigate up");
    await tap("New thread");
    await tap("upstream");
    await type("Message", "started on the phone");
    await tap("Send message");
    await find("started on the phone");
    adb("shell", "input", "keyevent", "KEYCODE_BACK");
    await sleep(1500);
    shoot("5-new-thread");
    if (!seen("New thread")) await tap("Navigate up");
    await find(THREAD);
  });
  await step("the pairing survives a restart of the app", async () => {
    adb("shell", "am", "force-stop", PACKAGE);
    launch();
    await find(THREAD);
  });
  await step("the app reconnects after the server restarts", async () => {
    await stopped(server);
    await until("the app to notice", 30, () => nodes().some((node) => node.text.startsWith("Reconnecting to")));
    shoot("6-reconnecting");
    server = await startServer();
    await until("the app to reconnect", 60, () => {
      const screen = nodes();
      return screen.some((node) => node.text === THREAD) && !screen.some((node) => node.text.startsWith("Reconnecting to"));
    });
  });
  await step("the environment can be removed", async () => {
    await tap("Environments");
    await find("Connected");
    shoot("7-environments");
    const remove = await until("the remove button", 10, () =>
      nodes().find((node) => node.description.startsWith("Remove ")),
    );
    adb("shell", "input", "tap", String(remove.x), String(remove.y));
    await tap("Remove");
    await until("the environment to go", 10, () => !seen("Connected"));
  });
} catch (error) {
  shoot("failure");
  console.error(nodes().map((node) => node.text || node.description).filter(Boolean));
  console.error(adb("logcat", "-d", "AndroidRuntime:E", "DEBUG:F", "*:S"));
  console.error(error.message);
  process.exitCode = 1;
} finally {
  await stopped(server);
}
