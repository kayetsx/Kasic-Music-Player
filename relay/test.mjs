// Host and guests through a real relay: invite, waiting room, allow/deny, state, add, kick, end.
import assert from "node:assert/strict";
import WebSocket from "ws";
import { start } from "./server.mjs";

const wss = start(8799);
const open = (q) => new Promise((ok) => { const w = new WebSocket(`ws://localhost:8799/?${q}`); const inbox = []; w.on("message", (d) => inbox.push(JSON.parse(d))); w.on("open", () => ok({ w, inbox, send: (o) => w.send(JSON.stringify(o)) })); });
const until = async (box, t, pred = () => true) => { for (let i = 0; i < 100; i++) { const k = box.inbox.findIndex((x) => x.t === t && pred(x)); if (k >= 0) return box.inbox.splice(k, 1)[0]; await new Promise((r) => setTimeout(r, 10)); } throw new Error("no " + t); };
const quiet = async (box, t) => { await new Promise((r) => setTimeout(r, 60)); assert.equal(box.inbox.some((m) => m.t === t), false, `unexpected ${t}`); };

const host = await open("role=host");
const { code } = await until(host, "hello");
assert.match(code, /^[A-Za-z0-9_-]{22}$/, "invite token is long and random");
host.send({ t: "state", items: [{ url: "https://www.youtube.com/watch?v=aaaaaaaaaaa" }], index: 0, pos: 1000, playing: true, at: 1 });
host.send({ t: "state", index: 0, pos: 2000, playing: true, at: 2 }); // no items: queue unchanged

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
assert.equal(late.items.length, 1, "and the cached queue");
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
for (const q of ["code=ZZZZZ", "code=" + "A".repeat(22)]) assert.equal((await until(await open(q), "error")).m, "This invite has ended or isn't valid");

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
host.w.close();
await until(cara, "end");
wss.close();
console.log("relay ok");
process.exit(0);
