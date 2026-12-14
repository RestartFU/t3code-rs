import { readFileSync } from "node:fs";
import WebSocket from "ws";

const [daemonPort, directPort, daemonServerPid, , daemonLog] = process.argv.slice(2);
const devToken = process.env.T3CODE_DEV_AUTH_TOKEN;
const failures = [];
const subtle = globalThis.crypto.subtle;

function check(label, condition, detail) {
  console.log(`${condition ? "ok  " : "FAIL"} ${label}${detail ? `: ${detail}` : ""}`);
  if (!condition) failures.push(label);
}

const b64url = (bytes) => Buffer.from(bytes).toString("base64url");
const sha256 = async (text) => b64url(await subtle.digest("SHA-256", new TextEncoder().encode(text)));
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const base = (port) => `http://127.0.0.1:${port}`;

async function newKey() {
  const pair = await subtle.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign"]);
  const { kty, crv, x, y } = await subtle.exportKey("jwk", pair.publicKey);
  return { privateKey: pair.privateKey, jwk: { kty, crv, x, y } };
}

async function proof(key, method, url, accessToken) {
  const header = b64url(JSON.stringify({ typ: "dpop+jwt", alg: "ES256", jwk: key.jwk }));
  const claims = { htm: method, htu: url, jti: crypto.randomUUID(), iat: Math.floor(Date.now() / 1000) };
  if (accessToken) claims.ath = await sha256(accessToken);
  const payload = b64url(JSON.stringify(claims));
  const signature = await subtle.sign({ name: "ECDSA", hash: "SHA-256" }, key.privateKey, new TextEncoder().encode(`${header}.${payload}`));
  return `${header}.${payload}.${b64url(signature)}`;
}

function headerList(response) {
  return [...response.headers.entries()].filter(([name]) => name !== "date" && name !== "content-length");
}

async function timed(work) {
  const started = performance.now();
  const value = await work();
  return { value, ms: performance.now() - started };
}

async function post(port, path, { authorization, dpop, json, form } = {}) {
  const headers = {};
  if (authorization) headers.authorization = authorization;
  if (dpop) headers.dpop = dpop;
  let body;
  if (json) {
    headers["content-type"] = "application/json";
    body = JSON.stringify(json);
  }
  if (form) {
    headers["content-type"] = "application/x-www-form-urlencoded";
    body = new URLSearchParams(form).toString();
  }
  const response = await fetch(`${base(port)}${path}`, { method: "POST", headers, body });
  return { response, text: await response.text() };
}

async function session(port, dpopKey) {
  const pairing = await post(port, "/api/auth/pairing-token", { authorization: `Bearer ${devToken}`, json: {} });
  const credential = JSON.parse(pairing.text).credential;
  const url = `${base(port)}/oauth/token`;
  const exchanged = await post(port, "/oauth/token", {
    dpop: dpopKey ? await proof(dpopKey, "POST", url) : undefined,
    form: {
      grant_type: "urn:ietf:params:oauth:grant-type:token-exchange",
      subject_token: credential,
      subject_token_type: "urn:t3:params:oauth:token-type:environment-bootstrap",
      requested_token_type: "urn:ietf:params:oauth:token-type:access_token",
    },
  });
  if (!exchanged.response.ok) throw new Error(`token exchange ${exchanged.response.status}: ${exchanged.text}`);
  const token = JSON.parse(exchanged.text);
  const scheme = token.token_type;
  const sessionUrl = `${base(port)}/api/auth/session`;
  const state = await fetch(sessionUrl, {
    headers: {
      authorization: `${scheme} ${token.access_token}`,
      ...(dpopKey ? { dpop: await proof(dpopKey, "GET", sessionUrl, token.access_token) } : {}),
    },
  }).then((response) => response.json());
  return { port, key: dpopKey, scheme, token: token.access_token, sessionId: state.sessionId };
}

async function ticket(client, use = "rpc", reuseProof) {
  const path = `/api/auth/websocket-ticket/${use}`;
  const dpop = client.key ? (reuseProof ?? (await proof(client.key, "POST", `${base(client.port)}${path}`, client.token))) : undefined;
  const result = await post(client.port, path, { authorization: `${client.scheme} ${client.token}`, dpop });
  return { ...result, dpop };
}

async function open(client, ticketValue) {
  let url = `ws://127.0.0.1:${client.port}/ws?wsTicket=${encodeURIComponent(ticketValue)}&orchestrationProtocol=2`;
  if (client.key) {
    url += `&dpop=${encodeURIComponent(await proof(client.key, "GET", `${base(client.port)}/ws`, ticketValue))}`;
  }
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
  const upgradeHeaders = await new Promise((resolve, reject) => {
    socket.once("upgrade", (response) => resolve(response.headers));
    socket.once("unexpected-response", (_, response) => reject(new Error(`upgrade ${response.statusCode}`)));
    socket.once("error", reject);
  });
  await new Promise((resolve) => (socket.readyState === WebSocket.OPEN ? resolve() : socket.once("open", resolve)));
  const call = (id, tag) => {
    const exit = new Promise((resolve) =>
      waiters.push({ match: (text) => text.includes(`"requestId":"${id}"`) && text.includes('"Exit"'), resolve }),
    );
    socket.send(JSON.stringify({ _tag: "Request", id, tag, payload: {}, headers: [] }));
    return exit.then((text) => JSON.parse(text));
  };
  return { socket, call, upgradeHeaders };
}

const withoutTrace = (body) => JSON.stringify({ ...JSON.parse(body), traceId: undefined });
const ticketShape = (text) => {
  const body = JSON.parse(text);
  return Object.keys(body).join(",") === "ticket,expiresAt" && /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z$/.test(body.expiresAt);
};

const clients = {};
for (const [name, port] of [["daemon", daemonPort], ["direct", directPort]]) {
  const learn = await post(port, "/api/auth/websocket-ticket/rpc", { authorization: `Bearer ${devToken}` });
  check(`${name}: dev ticket`, learn.response.ok, String(learn.response.status));
  clients[name] = {
    bearer: await session(port),
    dpop: await session(port, await newKey()),
  };
  check(`${name}: bearer session`, clients[name].bearer.scheme === "Bearer" && Boolean(clients[name].bearer.sessionId));
  check(`${name}: dpop session`, clients[name].dpop.scheme === "DPoP" && Boolean(clients[name].dpop.sessionId));
}

for (const kind of ["bearer", "dpop"]) {
  const daemonTicket = await ticket(clients.daemon[kind]);
  const directTicket = await ticket(clients.direct[kind]);
  check(`${kind} ticket status matches`, daemonTicket.response.status === 200 && directTicket.response.status === 200, `${daemonTicket.response.status} ${directTicket.response.status} ${daemonTicket.text.slice(0, 160)}`);
  check(`${kind} ticket body shape matches`, ticketShape(daemonTicket.text) && ticketShape(directTicket.text), daemonTicket.text.slice(0, 80));
  check(
    `${kind} ticket headers match`,
    JSON.stringify(headerList(daemonTicket.response)) === JSON.stringify(headerList(directTicket.response)),
    `${JSON.stringify(headerList(daemonTicket.response))} vs ${JSON.stringify(headerList(directTicket.response))}`,
  );
  const sockets = {};
  for (const [name, result] of [["daemon", daemonTicket], ["direct", directTicket]]) {
    sockets[name] = await open(clients[name][kind], JSON.parse(result.text).ticket);
    const probe = await sockets[name].call("p1", "server.probe");
    check(`${name}: ${kind} socket works`, probe.exit?._tag === "Success");
  }
  const upgradeNames = (headers) => Object.keys(headers).filter((name) => name !== "sec-websocket-accept").sort().join(",");
  check(`${kind} upgrade headers match`, upgradeNames(sockets.daemon.upgradeHeaders) === upgradeNames(sockets.direct.upgradeHeaders), `${upgradeNames(sockets.daemon.upgradeHeaders)} vs ${upgradeNames(sockets.direct.upgradeHeaders)}`);
  sockets.daemon.socket.close();
  sockets.direct.socket.close();
}

{
  const replays = {};
  for (const name of ["daemon", "direct"]) {
    const first = await ticket(clients[name].dpop);
    const second = await ticket(clients[name].dpop, "rpc", first.dpop);
    replays[name] = second;
  }
  check(
    "replayed DPoP proof is refused the same way",
    replays.daemon.response.status === replays.direct.response.status && withoutTrace(replays.daemon.text) === withoutTrace(replays.direct.text),
    `${replays.daemon.response.status} ${replays.daemon.text.slice(0, 160)}`,
  );
}

{
  const descriptors = {};
  for (const [name, port] of [["daemon", daemonPort], ["direct", directPort]]) {
    descriptors[name] = await fetch(`${base(port)}/.well-known/t3/environment`, { headers: { "accept-encoding": "gzip" } });
    await descriptors[name].arrayBuffer();
  }
  check(
    "descriptor headers match",
    JSON.stringify(headerList(descriptors.daemon).filter(([name]) => name !== "etag")) === JSON.stringify(headerList(descriptors.direct).filter(([name]) => name !== "etag")),
    `${JSON.stringify(headerList(descriptors.daemon))} vs ${JSON.stringify(headerList(descriptors.direct))}`,
  );
}

const stallMs = Number(process.env.T3CODE_TEST_STALL_MS ?? 15000);
const stallStarted = performance.now();
process.kill(Number(daemonServerPid), "SIGUSR2");
await sleep(200);
const stalledDescriptor = await timed(() => fetch(`${base(daemonPort)}/.well-known/t3/environment`, { headers: { "accept-encoding": "gzip" } }).then((response) => response.json()));
check("descriptor answers while the server is stalled", stalledDescriptor.ms < 1_000 && Boolean(stalledDescriptor.value.environmentId), `${stalledDescriptor.ms.toFixed(1)} ms`);
const stalled = {};
await Promise.all(
  ["bearer", "dpop"].map(async (kind) => {
    const minted = await timed(() => ticket(clients.daemon[kind]));
    check(`${kind} ticket while the server is stalled`, minted.value.response.status === 200 && minted.ms < 500, `${minted.ms.toFixed(1)} ms`);
    const opened = await timed(() => open(clients.daemon[kind], JSON.parse(minted.value.text).ticket));
    check(`${kind} socket opens while the server is stalled`, opened.ms < 500, `${opened.ms.toFixed(1)} ms`);
    stalled[kind] = opened.value;
  }),
);
const reconnectMs = performance.now() - stallStarted;
check("reconnect finished inside the stall", reconnectMs < stallMs - 1_000, `${reconnectMs.toFixed(0)} ms after the stall began`);
for (const kind of ["bearer", "dpop"]) {
  const probe = await timed(() => stalled[kind].call("p2", "server.probe"));
  check(`${kind} early socket works after the stall`, probe.value.exit?._tag === "Success", `${probe.ms.toFixed(0)} ms`);
  stalled[kind].socket.close();
}

{
  const revoked = {};
  for (const name of ["daemon", "direct"]) {
    const client = clients[name].bearer;
    const revoke = await post(client.port, "/api/auth/clients/revoke", { authorization: `Bearer ${devToken}`, json: { sessionId: client.sessionId } });
    check(`${name}: revoke`, revoke.response.ok, String(revoke.response.status));
    revoked[name] = await ticket(client);
  }
  check(
    "revoked session is refused the same way",
    revoked.daemon.response.status === 401 && revoked.daemon.response.status === revoked.direct.response.status && withoutTrace(revoked.daemon.text) === withoutTrace(revoked.direct.text),
    `${revoked.daemon.response.status} ${revoked.daemon.text.slice(0, 160)}`,
  );
}

const log = readFileSync(daemonLog, "utf8");
check("daemon issued tickets itself", log.includes("issued a websocket ticket without the server"));
check("daemon accepted sockets early", log.includes("accepted a socket before the server answered"));
check("daemon served the descriptor during the stall", log.includes("served the environment descriptor from the last answer"));
check("server never refused an early socket", !log.includes("the server refused a socket"));

console.log(failures.length === 0 ? "FAST PATHS PASSED" : `${failures.length} FAILED`);
process.exit(failures.length === 0 ? 0 : 1);
