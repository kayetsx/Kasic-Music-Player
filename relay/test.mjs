// Host and guests through a real relay: invite, waiting room, allow/deny, state, add, kick, dropped phones, limits, end.
import assert from "node:assert/strict";
import WebSocket from "ws";
import { start } from "./server.mjs";

const wss = start(8799, undefined, 300);
const open = (q) => new Promise((ok) => { const w = new WebSocket(`ws://localhost:8799/?${q}`); const inbox = []; w.on("message", (d) => inbox.push(JSON.parse(d))); w.on("open", () => ok({ w, inbox, send: (o) => w.send(JSON.stringify(o)) })); });
const until = async (box, t, pred = () => true) => { for (let i = 0; i < 100; i++) { const k = box.inbox.findIndex((x) => x.t === t && pred(x)); if (k >= 0) return box.inbox.splice(k, 1)[0]; await new Promise((r) => setTimeout(r, 10)); } throw new Error("no " + t); };
const quiet = async (box, t) => { await new Promise((r) => setTimeout(r, 60)); assert.equal(box.inbox.some((m) => m.t === t), false, `unexpected ${t}`); };

const host = await open("role=host");
const { code, secret } = await until(host, "hello");
assert.match(code, /^[A-Za-z0-9_-]{22}$/, "invite token is long and random");
host.send({ t: "state", items: [{ url: "https://www.youtube.com/watch?v=aaaaaaaaaaa", title: 7, extra: { deep: [[]] } }], index: 0, pos: 1000, playing: true, at: 1 });
host.send({ t: "state", index: 0, pos: 2000, playing: true, at: 2 }); // no items: queue unchanged

// asking whether an invite still works disturbs nobody
assert.equal((await until(await open("peek=" + code), "peek")).open, true);
assert.equal((await until(await open("peek=" + "A".repeat(22)), "peek")).open, false);
await quiet(host, "roster");

// a guest waits, sees nothing, until the host lets them in
const ana = await open(`code=${code}&name=Ana`);
await until(ana, "waiting");
const knock = await until(host, "roster", (m) => m.waiting.length === 1);
assert.equal(knock.waiting[0].name, "Ana");
await quiet(ana, "state");
ana.send({ t: "add", item: { url: "x" } }); // not in yet: ignored
await quiet(host, "add");
host.send({ t: "admit", id: knock.waiting[0].id, ok: true });
await until(ana, "hello");
const late = await until(ana, "state");
assert.equal(late.pos, 2000, "let-in guest gets the newest state");
assert.deepEqual(late.items, [{ url: "https://www.youtube.com/watch?v=aaaaaaaaaaa", title: "", artist: "", thumb: "" }], "and the cached queue, known fields only");
assert.equal((await until(host, "roster", (m) => m.guests.length === 1)).guests[0].name, "Ana");

ana.send({ t: "add", item: { url: "x" }, next: true });
const add = await until(host, "add");
assert.equal(add.next, true); assert.equal(add.from, "Ana");
ana.send({ t: "state", index: 9 }); // guests can't steer
await quiet(host, "state");

// a second guest is turned away
const bob = await open(`code=${code}&name=Bob`);
const k2 = await until(host, "roster", (m) => m.waiting.length === 1);
host.send({ t: "admit", id: k2.waiting[0].id, ok: false });
assert.equal((await until(bob, "error")).m, "The host didn't let you in");

// wrong or guessed codes get nothing
for (const q of ["code=ZZZZZ", "code=" + "A".repeat(22)]) assert.equal((await until(await open(q), "error")).m, "Link not found. This session has ended.");

// kick, then end
host.send({ t: "kick", id: knock.waiting[0].id });
assert.equal((await until(ana, "error")).m, "The host removed you from the session");
// gone from the list at once
assert.ok(!(await until(host, "roster", (m) => !m.guests.some((g) => g.name === "Ana"))).guests.some((g) => g.name === "Ana"));
// junk from anyone doesn't crash the relay
for (const junk of ["null", "1", '"x"', "[]", "{}"]) host.w.send(junk);
host.send({ t: "ping", c: 1 });
await until(host, "pong");
// approval off: waiting guests come in, new ones walk straight in
const dee = await open(`code=${code}&name=Dee`);
await until(dee, "waiting");
host.send({ t: "approve", on: false });
await until(dee, "hello");
const eve = await open(`code=${code}&name=Eve`);
await until(eve, "hello");
const both = await until(host, "roster", (m) => m.guests.length === 2);
assert.equal(both.approve, false);
// removing someone with approval off turns it back on
host.send({ t: "kick", id: both.guests.find((g) => g.name === "Eve").id });
assert.equal((await until(host, "roster", (m) => m.approve === true)).approve, true);
host.send({ t: "approve", on: true });
const cara = await open(`code=${code}&name=Cara`);
await until(cara, "waiting");
host.w.close(1000);
await until(cara, "end");
// an ended session's link is dead for good
const dead = await until(await open(`code=${code}&name=Cara`), "error");
assert.equal(dead.m, "Link not found. This session has ended."); assert.equal(dead.gone, true);

// a dropped host: guests stay, a wrong secret gets nothing, the right one takes the session back
const h = await open("role=host&approve=0");
const s1 = await until(h, "hello");
const gil = await open(`code=${s1.code}&name=Gil`);
const { ticket } = await until(gil, "hello");
h.w.terminate();
assert.equal((await until(await open(`role=host&resume=${s1.code}&secret=${"A".repeat(22)}`), "error")).gone, true);
assert.equal((await until(await open(`role=host&resume=${s1.code}`), "error")).gone, true);
const h2 = await open(`role=host&resume=${s1.code}&secret=${s1.secret}`);
assert.equal((await until(h2, "hello")).code, s1.code);
await new Promise((r) => setTimeout(r, 400)); // past the grace time: coming back cancelled it
await quiet(gil, "end");
// coming back while the old connection still looks open replaces it
const h3 = await open(`role=host&resume=${s1.code}&secret=${s1.secret}`);
await until(h3, "roster", (m) => m.guests.length === 1);

// a dropped guest walks back in with the ticket, without asking and without showing up twice
h3.send({ t: "approve", on: true });
const gil2 = await open(`code=${s1.code}&name=Other&ticket=${ticket}`);
await until(gil2, "hello");
await until(h3, "roster", (m) => m.approve && m.guests.length === 1 && m.guests[0].name === "Gil");
// even while strangers fill the waiting room
const strangers = [];
for (let i = 0; i < 10; i++) strangers.push(await open(`code=${s1.code}&name=S${i}`));
await until(h3, "roster", (m) => m.waiting.length === 10);
assert.match((await until(await open(`code=${s1.code}`), "error")).m, /full/);
gil2.w.terminate();
h3.inbox.length = 0; // only guest lists from here on
const gil2b = await open(`code=${s1.code}&ticket=${ticket}`);
await until(gil2b, "hello");
for (const s of strangers) s.w.terminate();
const { guests } = await until(h3, "roster", (m) => m.waiting.length === 0 && m.guests.length === 1);
// but not after being removed
h3.send({ t: "kick", id: guests[0].id });
await until(gil2b, "error");
const gil3 = await open(`code=${s1.code}&name=Gil&ticket=${ticket}`);
await until(gil3, "waiting");

// a host that never comes back ends it
h3.w.terminate();
await until(gil3, "end");

// everyone waiting is let in at once: only as many as there is room for
const full = await open("role=host&approve=0");
const { code: fullCode } = await until(full, "hello");
for (let i = 0; i < 18; i++) await until(await open(`code=${fullCode}`), "hello");
full.send({ t: "approve", on: true });
const crowd = [];
for (let i = 0; i < 5; i++) { crowd.push(await open(`code=${fullCode}`)); await until(crowd[i], "waiting"); }
full.send({ t: "approve", on: false });
await until(full, "roster", (m) => m.guests.length === 20 && m.waiting.length === 0);
for (const c of crowd.slice(2)) assert.match((await until(c, "error")).m, /full/);
full.w.close(1000);

// a guest that stops reading is dropped, instead of its unsent messages piling up
const big = await open("role=host&approve=0");
const slow = await open(`code=${(await until(big, "hello")).code}`);
await until(big, "roster", (m) => m.guests.length === 1);
slow.w._socket.pause();
const items = Array.from({ length: 240 }, () => ({ url: "u".repeat(100), title: "t".repeat(300), artist: "a".repeat(300), thumb: "h".repeat(250) }));
for (let i = 0; i < 100; i++) { big.send({ t: "state", items }); await new Promise((r) => setTimeout(r, 2)); }
await until(big, "roster", (m) => m.guests.length === 0);
big.w.close(1000);

// a phone that goes silent without closing is dropped; one that answers pings stays
start(8798, undefined, 300, 200);
const connect = (autoPong) => new Promise((ok) => { const w = new WebSocket("ws://localhost:8798/?role=host", { autoPong }); w.on("open", () => ok(w)); });
const mute = await connect(false), alive = await connect(true);
await new Promise((r) => mute.on("close", r));
await new Promise((r) => setTimeout(r, 300));
assert.equal(alive.readyState, WebSocket.OPEN);

// full relay: the next host is told so
const hosts = [];
for (let i = 0; i < 200; i++) hosts.push(await open("role=host"));
assert.match((await until(await open("role=host"), "error")).m, /^Too many sessions/);
console.log("relay ok");
process.exit(0);
