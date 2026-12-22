# Listen together relay

A small WebSocket server that passes play state between the phones in a session. It never touches audio: every phone streams the song itself.

```sh
npm install
npm test      # runs test.mjs against a relay on ports 8798 and 8799
npm start     # listens on PORT (8787) and HOST (all interfaces)
```

Sessions live in memory and end when the host ends them, or 30 seconds after the host's connection drops (`GRACE_MS`). A dropped phone comes back by itself: the host with a secret, a guest with a ticket, both handed out in `hello`. An invite is a random 22-character token; unless the host turns approval off, each guest waits until the host lets them in. Limits: 200 sessions, 20 guests and 10 waiting per session, 256 KB per message. A phone that answers no ping for 2 minutes, or with 1 MB of messages it hasn't read, is dropped. Once a session has ended its link is dead: anyone opening it is told "Link not found".

On the server it runs as a systemd service (`kasic-relay.service`) bound to 127.0.0.1, behind nginx at `wss://kasic.kaye.my.id/session`. The relay sees every connection as coming from nginx, so nginx has to limit connections per visitor (`limit_conn` in that location, with the real IP restored when a CDN is in front).
