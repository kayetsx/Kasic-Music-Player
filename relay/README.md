# Listen together relay

A small WebSocket server that passes play state between the phones in a session. It never touches audio: every phone streams the song itself.

```sh
npm install
npm test      # runs test.mjs against a relay on a random port
npm start     # listens on PORT (8787) and HOST (all interfaces)
```

Sessions live in memory and end when the host leaves. An invite is a random 22-character token; unless the host turns approval off, each guest waits until the host lets them in. Limits: 500 sessions, 20 guests and 10 waiting per session, 256 KB per message.

On the server it runs as a systemd service (`kasic-relay.service`) bound to 127.0.0.1, behind nginx at `wss://kasic.kaye.my.id/session`.
