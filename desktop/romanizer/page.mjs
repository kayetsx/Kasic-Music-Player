// Runs in a hidden page of Kasic (src/romanizer.rs), which gives it LINES and waits for one message.
import { createLatin } from './latin.mjs';
createLatin('/dict')(window.LINES).then((lines) => window.ipc.postMessage(JSON.stringify({ lines })), (e) => window.ipc.postMessage(JSON.stringify({ error: String(e) })));
