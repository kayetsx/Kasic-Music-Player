// Listen together: passes messages between one host and its guests. It never sees audio,
// only what is playing, where, and the queue. Rooms live in memory and end when the host leaves.
// Joining needs the invite token (unguessable); by default the host also has to let each person in,
// so a leaked link alone gets nobody in. The host can switch that off (approve: false).
// A dropped phone can come back: the host within GRACE_MS with its secret, a guest with its ticket.
import { WebSocketServer } from "ws";
import { randomBytes, timingSafeEqual } from "node:crypto";

const PORT = Number(process.env.PORT ?? 8787);
const HOST = process.env.HOST; // on the server: 127.0.0.1, behind nginx, which limits connections per IP
const GRACE_MS = Number(process.env.GRACE_MS ?? 30_000);
// a room keeps up to MAX_BYTES of queue, up to twice that in memory, and MAX_UNSENT for each stalled phone: 200 full rooms took 232 MB. Keep the service's MemoryMax well above
const MAX_ROOMS = 200, MAX_GUESTS = 20, MAX_WAITING = 10, MAX_TICKETS = 100;
const MAX_UNSENT = 1_000_000; // bytes waiting for a phone that stopped reading, before it is dropped
const SILENT_MS = 120_000; // a phone that answers no ping for this long is gone, even if its connection never closed
const MAX_ITEMS = 500, MAX_BYTES = 256 * 1024; // the first 0.2 build sends up to 500 songs at once
const TOKEN = /^[A-Za-z0-9_-]{22}$/; // 16 random bytes, base64url
const rooms = new Map(); // token -> { host, secret, approve, guests: Map<id, {ws, name, ticket}>, waiting: same, tickets: Map<ticket, name>, state, gone }
let nextId = 1;

const random = () => randomBytes(16).toString("base64url");
const same = (a, b) => TOKEN.test(a) && timingSafeEqual(Buffer.from(a), Buffer.from(b));
const send = (ws, o) => {
  if (ws?.readyState !== 1) return;
  if (ws.bufferedAmount > MAX_UNSENT) return ws.terminate();
  ws.send(typeof o === "string" ? o : JSON.stringify(o));
};
const people = (map) => [...map].map(([id, g]) => ({ id, name: g.name }));
const roster = (room) => send(room.host, { t: "roster", guests: people(room.guests), waiting: people(room.waiting), approve: room.approve });
const num = (v) => (Number.isFinite(v) ? v : 0);
const str = (v, n) => (typeof v === "string" ? v.slice(0, n) : "");
/** A queue item rebuilt from the fields the phones use, so nothing else passes through. */
const item = (o) => ({ url: str(o?.url, 100), title: str(o?.title, 300), artist: str(o?.artist, 300), thumb: str(o?.thumb, 500) });

function refuse(ws, m, gone) { send(ws, { t: "error", m, gone }); ws.close(); }
/** The session is over for good (tokens are never used twice): `gone` tells the phone to forget the link. */
const notFound = (ws) => refuse(ws, "Link not found. This session has ended.", true);

function letIn(room, id, token) {
  const g = room.waiting.get(id);
  if (!g) return;
  room.waiting.delete(id);
  // checked at the door too, but several can wait for the same last place
  if (room.guests.size >= MAX_GUESTS) return refuse(g.ws, "This session is full");
  room.guests.set(id, g);
  room.tickets.set(g.ticket, g.name);
  if (room.tickets.size > MAX_TICKETS) room.tickets.delete(room.tickets.keys().next().value);
  send(g.ws, { t: "hello", code: token, ticket: g.ticket });
  if (room.state) send(g.ws, room.state);
}

function end(room, token) {
  clearTimeout(room.gone);
  for (const g of [...room.guests.values(), ...room.waiting.values()]) { send(g.ws, { t: "end" }); g.ws.close(); }
  rooms.delete(token);
}

export function start(port = PORT, host = HOST, grace = GRACE_MS, silent = SILENT_MS) {
  const wss = new WebSocketServer({ port, host, maxPayload: MAX_BYTES });
  const sweep = setInterval(() => { for (const ws of wss.clients) { if (Date.now() - ws.heard > silent) ws.terminate(); else ws.ping(); } }, silent / 4);
  wss.on("close", () => clearInterval(sweep));
  wss.on("connection", (ws, req) => {
    ws.heard = Date.now();
    ws.on("pong", () => { ws.heard = Date.now(); }); // answered by the WebSocket library, also when the app itself sleeps
    // a broken socket must not take the whole relay down
    ws.on("error", () => ws.terminate());
    const q = new URLSearchParams((req.url ?? "").split("?")[1] ?? "");
    // is this invite still good? Asked by the invite page and the apps before anyone knocks
    if (q.has("peek")) { send(ws, { t: "peek", open: rooms.has(q.get("peek")) }); return ws.close(); }
    const isHost = q.get("role") === "host";
    let room, token, id;
    if (isHost && q.has("resume")) {
      token = q.get("resume");
      room = rooms.get(token);
      if (!room || !same(q.get("secret"), room.secret)) return notFound(ws);
      clearTimeout(room.gone);
      // the old connection may still look open here after the phone changed networks
      const old = room.host;
      room.host = ws;
      old?.terminate();
      send(ws, { t: "hello", code: token, secret: room.secret });
      roster(room);
    } else if (isHost) {
      if (rooms.size >= MAX_ROOMS) return refuse(ws, "Too many sessions right now. Try again in a minute.");
      token = random();
      room = { host: ws, secret: random(), approve: q.get("approve") !== "0", guests: new Map(), waiting: new Map(), tickets: new Map(), state: null, gone: null };
      rooms.set(token, room);
      send(ws, { t: "hello", code: token, secret: room.secret });
    } else {
      token = q.get("code");
      room = rooms.get(token);
      if (!room) return notFound(ws);
      // let in before and dropped: no need to ask the host again
      const ticket = q.get("ticket");
      const back = room.tickets.get(ticket);
      if (back) for (const [oldId, g] of room.guests) if (g.ticket === ticket) { room.guests.delete(oldId); g.ws.terminate(); }
      if (room.guests.size >= MAX_GUESTS || (!back && room.waiting.size >= MAX_WAITING)) return refuse(ws, "This session is full");
      id = nextId++;
      const name = back ?? ((q.get("name") ?? "").replace(/\s+/g, " ").trim().slice(0, 40) || "Someone");
      room.waiting.set(id, { ws, name, ticket: back ? ticket : random() });
      if (back || !room.approve) letIn(room, id, token); else send(ws, { t: "waiting" });
      roster(room);
    }

    const handle = (m) => {
      if (m === null || typeof m !== "object") return;
      if (m.t === "ping") return send(ws, { t: "pong", c: num(m.c), s: Date.now() });
      if (!isHost) {
        const me = room.guests.get(id);
        if (m.t === "add" && m.item && me) send(room.host, { t: "add", item: item(m.item), next: m.next === true, from: me.name });
        return;
      }
      if (room.host !== ws) return;
      if (m.t === "state") {
        const s = { t: "state", index: num(m.index), pos: num(m.pos), playing: m.playing === true, at: num(m.at) };
        if (Array.isArray(m.items)) s.items = m.items.slice(0, MAX_ITEMS).map(item);
        // the queue is only sent when it changes: keep the last one for guests let in later
        room.state = { ...s, items: s.items ?? room.state?.items };
        const text = JSON.stringify(s);
        for (const g of room.guests.values()) send(g.ws, text);
      } else if (m.t === "admit") {
        const g = room.waiting.get(m.id);
        if (!g) return;
        if (m.ok === true) letIn(room, m.id, token);
        else { room.waiting.delete(m.id); refuse(g.ws, "The host didn't let you in"); }
        roster(room);
      } else if (m.t === "approve") {
        room.approve = m.on === true;
        // switched off: whoever is waiting comes in now
        if (!room.approve) for (const wid of [...room.waiting.keys()]) letIn(room, wid, token);
        roster(room);
      } else if (m.t === "kick") {
        const g = room.guests.get(m.id);
        if (!g) return;
        room.guests.delete(m.id);
        room.tickets.delete(g.ticket);
        refuse(g.ws, "The host removed you from the session");
        setTimeout(() => g.ws.terminate(), 2000).unref();
        // with approval off they could walk straight back in with the same link
        room.approve = true;
        roster(room);
      }
    };
    // whatever a message breaks, only its own connection pays for it
    ws.on("message", (data) => { ws.heard = Date.now(); try { handle(JSON.parse(data)); } catch { ws.terminate(); } });

    ws.on("close", (code) => {
      if (!isHost) { if (room.guests.delete(id) || room.waiting.delete(id)) roster(room); return; }
      if (room.host !== ws) return; // already came back on another connection
      room.host = null;
      // "End session" closes with 1000; anything else is a dropped phone, which gets a while to come back
      if (code === 1000) end(room, token);
      else room.gone = setTimeout(() => end(room, token), grace);
    });
  });
  return wss;
}

if (process.argv[1]?.endsWith("server.mjs")) {
  start();
  console.log(`relay on ${HOST ?? "*"}:${PORT}`);
}
