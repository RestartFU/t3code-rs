import { test } from "node:test";
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import fs from "node:fs";
import net from "node:net";
import os from "node:os";
import path from "node:path";

const preload = path.resolve(import.meta.dirname, "../../crates/t3-daemon/assets/preload.cjs");

const serverSource = `
const http = require("node:http");
const server = http.createServer((req, res) => {
  let body = "";
  req.on("data", (chunk) => (body += chunk));
  req.on("end", () => {
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({
      remoteAddress: req.socket.remoteAddress,
      remotePort: req.socket.remotePort,
      localAddress: req.socket.localAddress,
      localPort: req.socket.localPort,
      address: server.address(),
      nodeOptions: process.env.NODE_OPTIONS ?? null,
      handoff: process.env.T3CODE_DAEMON_HANDOFF ?? null,
      body,
    }));
  });
});
server.on("error", (error) => {
  console.log(JSON.stringify({ listenError: { code: error.code, syscall: error.syscall, port: error.port } }));
  process.exit(3);
});
server.listen(Number(process.argv[1]), process.argv[2], () => console.log(JSON.stringify({ listening: server.address() })));
`;

function start(reply, { port = 4321, host = "127.0.0.1", nodeOptions = "--max-old-space-size=512" } = {}) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "t3-preload-"));
  const socketPath = path.join(dir, "upstream.sock");
  const child = spawn(process.execPath, ["-e", serverSource, String(port), host], {
    env: {
      ...process.env,
      NODE_OPTIONS: `${nodeOptions} --require ${preload}`,
      T3CODE_DAEMON_NODE_OPTIONS: nodeOptions,
      T3CODE_DAEMON_HANDOFF: `3:${socketPath}`,
    },
    stdio: ["ignore", "pipe", "inherit", "pipe"],
  });
  const handoff = child.stdio[3];
  const request = new Promise((resolve) => {
    let buffered = "";
    handoff.on("data", (chunk) => {
      buffered += chunk;
      if (buffered.includes("\n")) {
        const parsed = JSON.parse(buffered.split("\n")[0]);
        handoff.write(JSON.stringify(reply) + "\n");
        resolve(parsed);
      }
    });
  });
  const stdout = new Promise((resolve) => {
    let out = "";
    child.stdout.on("data", (chunk) => {
      out += chunk;
      if (out.includes("\n")) resolve(JSON.parse(out.split("\n")[0]));
    });
  });
  return { child, socketPath, request, stdout, dir };
}

function rawRequest(socketPath, header, httpText) {
  return new Promise((resolve, reject) => {
    const socket = net.createConnection(socketPath);
    let response = "";
    socket.on("connect", () => {
      socket.write(header);
      setTimeout(() => socket.write(httpText), 20);
    });
    socket.on("data", (chunk) => {
      response += chunk;
      const end = response.indexOf("\r\n\r\n");
      if (end !== -1) {
        const length = Number(/content-length: (\d+)/i.exec(response)?.[1] ?? 0);
        if (response.length >= end + 4 + length) {
          socket.end();
          resolve(JSON.parse(response.slice(end + 4, end + 4 + length)));
        }
      }
    });
    socket.on("error", reject);
    setTimeout(() => reject(new Error("timed out")), 5_000);
  });
}

test("redirects the listen, reports the public address and keeps the peer", async (t) => {
  const server = start({ ok: true, address: "127.0.0.1", family: "IPv4", port: 4321 });
  t.after(() => server.child.kill());
  assert.deepEqual(await server.request, { host: "127.0.0.1", port: 4321, ipv6Only: false });
  assert.deepEqual((await server.stdout).listening, { address: "127.0.0.1", family: "IPv4", port: 4321 });
  const body = await rawRequest(
    server.socketPath,
    "T3PEER IPv4 100.64.1.2 50123 127.0.0.1 4321\r\n",
    "POST /echo HTTP/1.1\r\nHost: 127.0.0.1:4321\r\nContent-Length: 5\r\n\r\nhello",
  );
  assert.equal(body.remoteAddress, "100.64.1.2");
  assert.equal(body.remotePort, 50123);
  assert.equal(body.localAddress, "127.0.0.1");
  assert.equal(body.localPort, 4321);
  assert.deepEqual(body.address, { address: "127.0.0.1", family: "IPv4", port: 4321 });
  assert.equal(body.nodeOptions, "--max-old-space-size=512");
  assert.equal(body.handoff, null);
  assert.equal(body.body, "hello");
});

test("header and request in one write", async (t) => {
  const server = start({ ok: true, address: "::", family: "IPv6", port: 4322 }, { port: 4322, host: "::" });
  t.after(() => server.child.kill());
  await server.stdout;
  const body = await new Promise((resolve, reject) => {
    const socket = net.createConnection(server.socketPath);
    let response = "";
    socket.on("connect", () =>
      socket.write("T3PEER IPv6 ::ffff:10.0.0.9 40000 ::ffff:127.0.0.1 4322\r\nGET / HTTP/1.1\r\nHost: x\r\n\r\n"),
    );
    socket.on("data", (chunk) => {
      response += chunk;
      const end = response.indexOf("\r\n\r\n");
      const length = Number(/content-length: (\d+)/i.exec(response)?.[1] ?? -1);
      if (end !== -1 && length >= 0 && response.length >= end + 4 + length) {
        socket.end();
        resolve(JSON.parse(response.slice(end + 4, end + 4 + length)));
      }
    });
    socket.on("error", reject);
    setTimeout(() => reject(new Error("timed out")), 5_000);
  });
  assert.equal(body.remoteAddress, "::ffff:10.0.0.9");
  assert.equal(body.address.family, "IPv6");
});

test("a connection without the peer header is dropped", async (t) => {
  const server = start({ ok: true, address: "127.0.0.1", family: "IPv4", port: 4323 }, { port: 4323 });
  t.after(() => server.child.kill());
  await server.stdout;
  const closed = await new Promise((resolve) => {
    const socket = net.createConnection(server.socketPath);
    socket.on("connect", () => socket.write("GET / HTTP/1.1\r\nHost: x\r\n\r\n"));
    let got = "";
    socket.on("data", (chunk) => (got += chunk));
    socket.on("close", () => resolve(got));
  });
  assert.equal(closed, "");
});

test("a failed public bind surfaces as the listen error Node would raise", async (t) => {
  const server = start(
    { ok: false, code: "EADDRINUSE", errno: -98, message: "address already in use" },
    { port: 4324 },
  );
  t.after(() => server.child.kill());
  assert.deepEqual((await server.stdout).listenError, { code: "EADDRINUSE", syscall: "listen", port: 4324 });
});
