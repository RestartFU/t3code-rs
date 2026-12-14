import WebSocket from "ws";

const [daemonPort, directPort, daemonServerPid, directServerPid] = process.argv.slice(2).map(Number);
const token = process.env.T3CODE_DEV_AUTH_TOKEN;
const failures = [];
const rejections = {};

function check(label, condition, detail) {
  console.log(`${condition ? "ok  " : "FAIL"} ${label}${detail ? `: ${detail}` : ""}`);
  if (!condition) failures.push(label);
}

async function ticket(port) {
  const response = await fetch(`http://127.0.0.1:${port}/api/auth/websocket-ticket/rpc`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}` },
  });
  if (!response.ok) throw new Error(`ticket ${response.status}: ${await response.text()}`);
  const body = await response.json();
  return body.ticket;
}

async function connect(port, query = "") {
  const started = performance.now();
  const url = `ws://127.0.0.1:${port}/ws?wsTicket=${encodeURIComponent(await ticket(port))}&orchestrationProtocol=2${query}`;
  const socket = new WebSocket(url, { perMessageDeflate: true });
  const frames = [];
  const waiters = [];
  socket.on("message", (data) => {
    const text = data.toString("utf8");
    frames.push(text);
    for (const waiter of [...waiters]) {
      if (waiter.match(text)) {
        waiters.splice(waiters.indexOf(waiter), 1);
        waiter.resolve(text);
      }
    }
  });
  await new Promise((resolve, reject) => {
    socket.once("open", resolve);
    socket.once("unexpected-response", (_, response) => reject(new Error(`upgrade ${response.statusCode}`)));
    socket.once("error", reject);
  });
  const opened = performance.now() - started;
  const next = (match, timeoutMs = 30_000) =>
    new Promise((resolve, reject) => {
      const timer = setTimeout(() => reject(new Error("timed out")), timeoutMs);
      waiters.push({ match, resolve: (text) => (clearTimeout(timer), resolve(text)) });
    });
  return { socket, opened, frames, next, extensions: socket.extensions };
}

async function call(connection, id, tag, payload = {}) {
  const exit = connection.next((text) => text.includes(`"requestId":"${id}"`) && text.includes('"Exit"'));
  connection.socket.send(JSON.stringify({ _tag: "Request", id, tag, payload, headers: [] }));
  return JSON.parse(await exit);
}

async function pingMs(connection) {
  const started = performance.now();
  const pong = connection.next((text) => text === '{"_tag":"Pong"}', 60_000);
  connection.socket.send('{"_tag":"Ping"}');
  await pong;
  return performance.now() - started;
}

async function rejectedUpgrade(port) {
  return new Promise((resolve) => {
    const socket = new WebSocket(`ws://127.0.0.1:${port}/ws?wsTicket=bogus&orchestrationProtocol=2`);
    socket.once("unexpected-response", (_, response) => {
      let body = "";
      response.on("data", (chunk) => (body += chunk));
      response.on("end", () => resolve({ status: response.statusCode, body }));
    });
    socket.once("open", () => resolve({ status: 101, body: "" }));
    socket.once("error", () => resolve({ status: -1, body: "" }));
  });
}

const withoutTrace = (body) => JSON.stringify({ ...JSON.parse(body), traceId: undefined });
const stall = (pid) => process.kill(pid, "SIGUSR2");
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

for (const [name, port] of [
  ["daemon", daemonPort],
  ["direct", directPort],
]) {
  const index = await fetch(`http://127.0.0.1:${port}/`, { redirect: "manual" });
  check(`${name}: GET / answers`, index.status < 500, String(index.status));
  const rejected = await rejectedUpgrade(port);
  check(`${name}: bad ticket is refused`, rejected.status === 401 || rejected.status === 403, `${rejected.status} ${rejected.body.slice(0, 120)}`);
  rejections[name] = rejected;
  const connection = await connect(port);
  check(`${name}: permessage-deflate negotiated`, connection.extensions.includes("permessage-deflate"), connection.extensions);
  check(`${name}: websocket opens`, true, `${connection.opened.toFixed(1)} ms, extensions ${JSON.stringify(connection.extensions)}`);
  const probe = await call(connection, "1", "server.probe");
  check(`${name}: server.probe succeeds`, probe.exit?._tag === "Success", JSON.stringify(probe.exit).slice(0, 120));
  const config = await call(connection, "2", "server.getConfig");
  check(`${name}: server.getConfig succeeds`, config.exit?._tag === "Success", `${JSON.stringify(config).length} bytes`);
  check(`${name}: ping`, true, `${(await pingMs(connection)).toFixed(1)} ms`);
  connection.socket.close();
}

check(
  "daemon refuses a bad ticket exactly like the server",
  rejections.daemon.status === rejections.direct.status && withoutTrace(rejections.daemon.body) === withoutTrace(rejections.direct.body),
);

const daemonConnection = await connect(daemonPort);
const directConnection = await connect(directPort);
stall(daemonServerPid);
stall(directServerPid);
await sleep(200);
const [daemonStalledPing, directStalledPing] = await Promise.all([pingMs(daemonConnection), pingMs(directConnection)]);
check("daemon answers ping while the server is stalled", daemonStalledPing < 1_000, `${daemonStalledPing.toFixed(1)} ms`);
console.log(`info direct ping while stalled: ${directStalledPing.toFixed(1)} ms`);
const probeAfter = await call(daemonConnection, "3", "server.probe");
check("daemon request completes after the stall", probeAfter.exit?._tag === "Success");

const split = await connect(daemonPort, "&frameParts=1&ackWindow=4");
const splitConfig = await call(split, "4", "server.getConfig");
check("daemon frameParts connection works", splitConfig.exit?._tag === "Success");

daemonConnection.socket.close();
directConnection.socket.close();
split.socket.close();

console.log(failures.length === 0 ? "ALL PASSED" : `${failures.length} FAILED`);
process.exit(failures.length === 0 ? 0 : 1);
