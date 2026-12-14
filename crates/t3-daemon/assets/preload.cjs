"use strict";

const fs = require("node:fs");
const net = require("node:net");
const http = require("node:http");

const handoff = process.env.T3CODE_DAEMON_HANDOFF;
const originalNodeOptions = process.env.T3CODE_DAEMON_NODE_OPTIONS;
delete process.env.T3CODE_DAEMON_HANDOFF;
delete process.env.T3CODE_DAEMON_NODE_OPTIONS;
if (originalNodeOptions) process.env.NODE_OPTIONS = originalNodeOptions;
else delete process.env.NODE_OPTIONS;

if (handoff) install(handoff);

function install(spec) {
  const separator = spec.indexOf(":");
  const control = spec.slice(0, separator);
  const fd = /^\d+$/.test(control) ? Number(control) : fs.openSync(control, "r+");
  const socketPath = spec.slice(separator + 1);
  const originalListen = net.Server.prototype.listen;
  let claimed = false;
  watchDatabase(fd);

  net.Server.prototype.listen = function (...args) {
    if (claimed || !(this instanceof http.Server)) return originalListen.apply(this, args);
    const target = readListenTarget(args);
    if (target === undefined) return originalListen.apply(this, args);
    claimed = true;
    redirect(this, target, fd, socketPath, originalListen);
    return this;
  };
}

function watchDatabase(fd) {
  const path = require("node:path");
  let sqlite;
  try {
    sqlite = require("node:sqlite");
  } catch {
    return;
  }
  const Original = sqlite.DatabaseSync;
  if (typeof Original !== "function") return;
  let reported = false;
  function DatabaseSync(location, ...rest) {
    if (!reported && typeof location === "string" && path.basename(location) === "statev2.sqlite") {
      reported = true;
      try {
        fs.writeSync(fd, JSON.stringify({ stateDir: path.dirname(path.resolve(location)) }) + "\n");
      } catch {}
    }
    return Reflect.construct(Original, [location, ...rest], new.target ?? Original);
  }
  DatabaseSync.prototype = Original.prototype;
  Object.setPrototypeOf(DatabaseSync, Original);
  try {
    sqlite.DatabaseSync = DatabaseSync;
    require("node:module").syncBuiltinESMExports();
  } catch {}
}

function readListenTarget(args) {
  const [first, second] = args;
  const callback = args.find((arg) => typeof arg === "function");
  if (first !== null && typeof first === "object") {
    if (first.path !== undefined || first.fd !== undefined || first.handle !== undefined) return undefined;
    return { port: Number(first.port ?? 0), host: first.host, ipv6Only: first.ipv6Only === true, callback };
  }
  if (typeof first === "number" || (typeof first === "string" && /^\d+$/.test(first))) {
    return { port: Number(first), host: typeof second === "string" ? second : undefined, ipv6Only: false, callback };
  }
  return undefined;
}

function redirect(server, target, fd, socketPath, originalListen) {
  let publicAddress = null;
  const originalAddress = server.address;
  server.address = function () {
    return publicAddress ?? originalAddress.call(this);
  };

  const originalEmit = server.emit;
  server.emit = function (event, ...rest) {
    if (event === "listening" && publicAddress === null) {
      const reply = exchange(fd, { host: target.host ?? null, port: target.port, ipv6Only: target.ipv6Only });
      if (!reply.ok) {
        server.emit = originalEmit;
        server.address = originalAddress;
        server.close();
        const error = new Error(`listen ${reply.code}: ${reply.message} ${target.host ?? "::"}:${target.port}`);
        Object.assign(error, {
          code: reply.code,
          errno: reply.errno,
          syscall: "listen",
          address: target.host ?? "::",
          port: target.port,
        });
        return originalEmit.call(this, "error", error);
      }
      publicAddress = { address: reply.address, family: reply.family, port: reply.port };
      return originalEmit.call(this, event, ...rest);
    }
    if (event === "connection") {
      const [socket] = rest;
      readPeerHeader(socket, (peer) => {
        if (peer === undefined) {
          socket.destroy();
          return;
        }
        definePeer(socket, peer);
        originalEmit.call(server, "connection", socket);
        socket.resume();
      });
      return true;
    }
    return originalEmit.call(this, event, ...rest);
  };

  try {
    fs.unlinkSync(socketPath);
  } catch {}
  if (target.callback) server.once("listening", target.callback);
  originalListen.call(server, { path: socketPath, readableAll: false, writableAll: false });
}

function exchange(fd, request) {
  fs.writeSync(fd, JSON.stringify(request) + "\n");
  const chunks = [];
  const buffer = Buffer.alloc(4096);
  for (;;) {
    const read = fs.readSync(fd, buffer, 0, buffer.length, null);
    if (read === 0) break;
    const chunk = Buffer.from(buffer.subarray(0, read));
    chunks.push(chunk);
    if (chunk.includes(0x0a)) break;
  }
  return JSON.parse(Buffer.concat(chunks).toString("utf8").split("\n")[0]);
}

const MAX_HEADER_BYTES = 512;

function readPeerHeader(socket, done) {
  let buffered = Buffer.alloc(0);
  const onData = (chunk) => {
    buffered = Buffer.concat([buffered, chunk]);
    const end = buffered.indexOf("\r\n");
    if (end === -1) {
      if (buffered.length > MAX_HEADER_BYTES) finish(undefined);
      return;
    }
    const peer = parsePeerHeader(buffered.subarray(0, end).toString("latin1"));
    const rest = buffered.subarray(end + 2);
    finish(peer, rest);
  };
  const onEnd = () => finish(undefined);
  const finish = (peer, rest) => {
    socket.off("data", onData);
    socket.off("end", onEnd);
    socket.off("error", onEnd);
    socket.pause();
    if (peer !== undefined && rest !== undefined && rest.length > 0) socket.unshift(rest);
    if (socket._handle) socket._handle._consumed = true;
    done(peer);
  };
  socket.on("data", onData);
  socket.once("end", onEnd);
  socket.once("error", onEnd);
}

function parsePeerHeader(line) {
  const parts = line.split(" ");
  if (parts.length !== 6 || parts[0] !== "T3PEER") return undefined;
  const [, family, remoteAddress, remotePort, localAddress, localPort] = parts;
  if (family !== "IPv4" && family !== "IPv6") return undefined;
  return {
    family,
    remoteAddress,
    remotePort: Number(remotePort),
    localAddress,
    localPort: Number(localPort),
  };
}

function definePeer(socket, peer) {
  for (const [key, value] of Object.entries({
    remoteAddress: peer.remoteAddress,
    remotePort: peer.remotePort,
    remoteFamily: peer.family,
    localAddress: peer.localAddress,
    localPort: peer.localPort,
    localFamily: peer.family,
  })) {
    Object.defineProperty(socket, key, { value, configurable: true, enumerable: true });
  }
  socket.address = () => ({ address: peer.localAddress, family: peer.family, port: peer.localPort });
}
