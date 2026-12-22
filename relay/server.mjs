// Listen together: passes messages between one host and its guests. It never sees audio,
// only what is playing, where, and the queue. Rooms live in memory and end when the host leaves.
// Joining needs the invite token (unguessable); by default the host also has to let each person in,
// so a leaked link alone gets nobody in. The host can switch that off (approve: false).
import { WebSocketServer } from "ws";
import { randomBytes } from "node:crypto";

const PORT = Number(process.env.PORT ?? 8787);
const HOST = process.env.HOST; // on the server: 127.0.0.1, behind nginx
const MAX_ROOMS = 500, MAX_GUESTS = 20, MAX_WAITING = 10;
const TOKEN = /^[A-Za-z0-9_-]{22}$/; // 16 random bytes, base64url
const rooms = new Map(); // token -> { host, approve, guests: Map<id, {ws, name}>, waiting: Map<id, {ws, name}>, state }
let nextId = 1;

const send = (ws, o) => { if (ws.readyState === 1) ws.send(typeof o === "string" ? o : JSON.stringify(o)); };
const people = (map) => [...map].map(([id, g]) => ({ id, name: g.name }));
const roster = (room) => send(room.host, { t: "roster", guests: people(room.guests), waiting: people(room.waiting), approve: room.approve });
function letIn(room, id, token) {
  const g = room.waiting.get(id);
  if (!g) return;
  room.waiting.delete(id);
  room.guests.set(id, g);
  send(g.ws, { t: "hello", code: token });
  if (room.state) send(g.ws, room.state);
}

export function start(port = PORT, host = HOST) {
  const wss = new WebSocketServer({ port, host, maxPayload: 256 * 1024 });
  wss.on("connection", (ws, req) => {
    // a broken socket must not take the whole relay down
    ws.on("error", () => ws.terminate());
    const q = new URLSearchParams((req.url ?? "").split("?")[1] ?? "");
    const isHost = q.get("role") === "host";
    let room, token, id;
    if (isHost) {
      if (rooms.size >= MAX_ROOMS) return ws.close(1013, "busy");
      token = randomBytes(16).toString("base64url");
      room = { host: ws, approve: q.get("approve") !== "0", guests: new Map(), waiting: new Map(), state: null };
      rooms.set(token, room);
      send(ws, { t: "hello", code: token });
    } else {
      token = q.get("code") ?? "";
      room = TOKEN.test(token) ? rooms.get(token) : undefined;
      if (!room) { send(ws, { t: "error", m: "This invite has ended or isn't valid" }); return ws.close(); }
      if (room.guests.size >= MAX_GUESTS || room.waiting.size >= MAX_WAITING) { send(ws, { t: "error", m: "This session is full" }); return ws.close(); }
      id = nextId++;
      const name = (q.get("name") ?? "").replace(/\s+/g, " ").trim().slice(0, 40) || "Someone";
      room.waiting.set(id, { ws, name });
      if (room.approve) send(ws, { t: "waiting" }); else letIn(room, id, token);
      roster(room);
    }

    ws.on("message", (data) => {
      let m;
      try { m = JSON.parse(data); } catch { return; }
      if (m === null || typeof m !== "object") return;
      if (m.t === "ping") return send(ws, { t: "pong", c: m.c, s: Date.now() });
      if (isHost) {
        if (m.t === "state") {
          // the queue is only sent when it changes: keep the last one for guests let in later
          room.state = { ...m, items: m.items ?? room.state?.items };
          const text = JSON.stringify(m);
          for (const g of room.guests.values()) send(g.ws, text);
        } else if (m.t === "admit") {
          const g = room.waiting.get(m.id);
          if (!g) return;
          if (m.ok) letIn(room, m.id, token);
          else { room.waiting.delete(m.id); send(g.ws, { t: "error", m: "The host didn't let you in" }); g.ws.close(); }
          roster(room);
        } else if (m.t === "approve") {
          room.approve = !!m.on;
          // switched off: whoever is waiting comes in now
          if (!room.approve) for (const wid of [...room.waiting.keys()]) letIn(room, wid, token);
          roster(room);
        } else if (m.t === "kick") {
          const g = room.guests.get(m.id);
          if (!g) return;
          room.guests.delete(m.id);
          send(g.ws, { t: "error", m: "The host removed you from the session" });
          g.ws.close();
          setTimeout(() => g.ws.terminate(), 2000).unref();
          // with approval off they could walk straight back in with the same link
          room.approve = true;
          roster(room);
        }
      } else if (m.t === "add" && m.item && room.guests.has(id)) {
        send(room.host, { t: "add", item: m.item, next: !!m.next, from: room.guests.get(id).name });
      }
    });

    ws.on("close", () => {
      if (isHost) {
        for (const g of [...room.guests.values(), ...room.waiting.values()]) { send(g.ws, { t: "end" }); g.ws.close(); }
        rooms.delete(token);
      } else if (room.guests.delete(id) || room.waiting.delete(id)) {
        roster(room);
      }
    });
  });
  return wss;
}

if (process.argv[1]?.endsWith("server.mjs")) {
  start();
  console.log(`relay on ${HOST ?? "*"}:${PORT}`);
}
