package app.kasic.android

import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import org.json.JSONArray
import org.json.JSONObject
import java.util.concurrent.TimeUnit
import kotlin.math.abs

/**
 * Listen together: the host's phone tells the others what plays and where, through a small relay
 * (relay/server.mjs); every phone streams the song itself. Runs in the player's process, beside the
 * player, so a session keeps going with the app closed. All state is touched on the main thread.
 * Getting in takes the invite link (a long random token) and, unless the host switched it off, the host's OK.
 */
object Session {
    // relay/server.mjs, behind nginx on the site's server
    private const val RELAY = "wss://kasic.kaye.my.id/session"
    internal const val SITE = "https://kasic.kaye.my.id"

    enum class Role { HOST, GUEST }
    data class Person(val id: Int, val name: String)

    var role by mutableStateOf<Role?>(null); private set
    /** The invite token, once the relay has opened the session. */
    var code by mutableStateOf<String?>(null); private set
    /** Guest: knocked, the host hasn't answered yet. */
    var waitingRoom by mutableStateOf(false); private set
    var guests by mutableStateOf(emptyList<Person>()); private set
    var waiting by mutableStateOf(emptyList<Person>()); private set
    /** Host setting, remembered: ask before letting people in. */
    var approve by mutableStateOf(true); private set
    /** Guest, and let in: songs picked here go to the host. While still waiting they play on this phone. */
    val listening get() = role == Role.GUEST && code != null
    /** Connecting, or what went wrong; null when all is well. */
    var status by mutableStateOf<String?>(null)
    var sheetOpen by mutableStateOf(false)
    /** An invite opened from a link, waiting for the user to say Join. */
    var invite by mutableStateOf<String?>(null)
    /** The signed-in account's name, if any: its first word is the default for [joinName]. */
    var myName: String? = null

    /** The service's player, set when it starts. */
    var player: Player? = null

    private val main by lazy { Handler(Looper.getMainLooper()) }
    private val prefs get() = Solver.app.getSharedPreferences("session", android.content.Context.MODE_PRIVATE)
    private val http = OkHttpClient.Builder().pingInterval(20, TimeUnit.SECONDS).build()
    private var ws: WebSocket? = null
    /** Relay clock minus this phone's clock, from ping/pong, so every phone agrees on "now". */
    private var offset = 0L
    private var lastPing = 0L
    /** The address that brings this phone back into its session after a dropped connection; null until it's in or waiting. */
    private var comeBack: String? = null
    private var joinUrl = ""
    private var joinToken = ""
    /** Invites whose session is over: their links can't be joined again. */
    private val ended = mutableStateListOf<String>()
    fun isEnded(token: String) = token in ended
    private var tries = 0
    // what the host last sent, to send again only when something changed
    private var sentQueue: List<String> = emptyList()
    private var sentIndex = -1
    private var sentPlaying = false
    private var sentPos = 0L
    private var sentAt = 0L
    // the queue a guest last received (state messages leave it out when it hasn't changed)
    private var gotItems: List<MediaItem> = emptyList()
    /** Guest: whether the host was playing, as last heard. */
    private var hostPlaying: Boolean? = null

    /** Asks the relay whether an invite's session is over, before anyone presses Join. */
    fun peek(token: String) {
        http.newWebSocket(Request.Builder().url("$RELAY?peek=$token").build(), object : WebSocketListener() {
            override fun onMessage(webSocket: WebSocket, text: String) {
                if (runCatching { JSONObject(text) }.getOrNull()?.opt("open") == false) main.post { ended.add(token) }
            }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null) }
        })
    }

    fun link() = code?.let { "$SITE/join#$it" }

    fun host() {
        approve = prefs.getBoolean("approve", true)
        open("$RELAY?role=host&approve=${if (approve) 1 else 0}", Role.HOST)
    }

    /** The name the host sees when this phone asks to join; the guest can change it, and it's remembered. */
    fun joinName(): String = prefs.getString("name", null)
        ?: myName?.trim()?.substringBefore(' ')?.takeIf { it.isNotEmpty() } ?: Build.MODEL

    fun join(token: String, name: String) {
        val n = name.trim().take(40).ifEmpty { joinName() }
        prefs.edit().putString("name", n).apply()
        joinToken = token
        joinUrl = "$RELAY?code=$token&name=${android.net.Uri.encode(n)}"
        open(joinUrl, Role.GUEST)
        invite = null
    }

    fun leave() { ws?.close(1000, null); reset() }

    fun setApproval(on: Boolean) {
        approve = on
        prefs.edit().putBoolean("approve", on).apply()
        ws?.send(JSONObject().put("t", "approve").put("on", on).toString())
    }

    fun admit(p: Person, ok: Boolean) { ws?.send(JSONObject().put("t", "admit").put("id", p.id).put("ok", ok).toString()) }
    /** The relay asks before letting anyone in from now on: so does this phone, or coming back after a lost connection would undo it. */
    fun remove(p: Person) { approve = true; ws?.send(JSONObject().put("t", "kick").put("id", p.id).toString()) }

    private fun reset() {
        main.removeCallbacks(reconnect); comeBack = null; tries = 0
        if (role != null) Solver.app.stopService(Intent(Solver.app, SessionService::class.java))
        if (role == Role.HOST) code?.let(ended::add)
        ws = null; role = null; code = null; waitingRoom = false; guests = emptyList(); waiting = emptyList()
        sentQueue = emptyList(); sentIndex = -1; gotItems = emptyList(); hostPlaying = null
    }

    private fun now() = System.currentTimeMillis() + offset

    private fun open(url: String, r: Role) {
        leave()
        role = r; status = CONNECTING
        // startService, not startForegroundService: a session refused at once may stop it before it shows its notification
        runCatching { Solver.app.startService(Intent(Solver.app, SessionService::class.java)) }.onFailure { android.util.Log.w("Kasic", "session service", it) }
        connect(url)
    }

    private fun connect(url: String) {
        ws = http.newWebSocket(Request.Builder().url(url).build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) { main.post { if (webSocket == ws) ping(webSocket) } }
            override fun onMessage(webSocket: WebSocket, text: String) {
                main.post { if (webSocket == ws) runCatching { handle(JSONObject(text)) }.onFailure { android.util.Log.w("Kasic", "session message", it) } }
            }
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(1000, null) }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) { main.post { if (webSocket == ws) dropped() } }
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                android.util.Log.w("Kasic", "session connection", t)
                main.post { if (webSocket == ws) dropped() }
            }
        })
    }

    private val reconnect = Runnable { comeBack?.let(::connect) }

    /** The connection went away without a goodbye: come back if this phone was in, for as long as the relay keeps the session (30 s). */
    private fun dropped() {
        if (comeBack != null && tries < RETRY_MS.size) {
            status = RECONNECTING
            main.postDelayed(reconnect, RETRY_MS[tries++])
        } else {
            val wasIn = comeBack != null
            reset()
            status = if (wasIn) "The connection to the session was lost." else "Couldn't reach the session. Check your connection and try again in a minute."
        }
    }

    private fun ping(w: WebSocket) { lastPing = System.currentTimeMillis(); w.send(JSONObject().put("t", "ping").put("c", lastPing).toString()) }

    private fun people(a: JSONArray?) = (0 until (a?.length() ?: 0)).mapNotNull { a!!.optJSONObject(it) }.map { Person(it.optInt("id"), it.optString("name")) }

    private fun handle(m: JSONObject) {
        when (m.optString("t")) {
            "hello" -> {
                val token = m.optString("code")
                code = token; waitingRoom = false; status = null; tries = 0
                sentQueue = emptyList() // after coming back, send everything again
                comeBack = if (role == Role.GUEST) "$joinUrl&ticket=${m.optString("ticket")}"
                    else m.optString("secret").ifEmpty { null }?.let { "$RELAY?role=host&resume=$token&secret=$it" }
                // switched while the connection was away: the relay still has the old answer
                if (role == Role.HOST) setApproval(approve)
            }
            "waiting" -> { code = null; waitingRoom = true; status = null; tries = 0; comeBack = joinUrl }
            "pong" -> {
                val sent = m.optLong("c"); val back = System.currentTimeMillis()
                offset = m.optLong("s") + (back - sent) / 2 - back
            }
            "roster" -> {
                guests = people(m.optJSONArray("guests")); waiting = people(m.optJSONArray("waiting"))
                approve = m.optBoolean("approve", approve)
                if (waiting.isNotEmpty()) sheetOpen = true // someone is knocking: show who
            }
            "error" -> { if (role == Role.GUEST && m.optBoolean("gone")) ended.add(joinToken); reset(); status = m.optString("m") }
            "end" -> { ended.add(joinToken); reset(); status = "The host ended the session" }
            "state" -> if (role == Role.GUEST && !waitingRoom) follow(m)
            "add" -> if (role == Role.HOST) m.optJSONObject("item")?.let(::item)?.let { item ->
                val p = player ?: return
                if (p.mediaItemCount >= MAX_QUEUE) return // enough songs for a day: nobody can fill this phone's memory
                if (p.mediaItemCount == 0) { p.setMediaItem(item); p.prepare(); p.play() }
                else p.addMediaItem(if (m.optBoolean("next")) p.currentMediaItemIndex + 1 else p.mediaItemCount, item)
                // the host may be on another screen or have the app closed: say it where they'll see it
                val who = m.optString("from").ifBlank { "A listener" }
                android.widget.Toast.makeText(Solver.app, "$who added: ${item.mediaMetadata.title}", android.widget.Toast.LENGTH_SHORT).show()
            }
        }
    }

    /** Guest: match the host's queue, song, position and play/pause. */
    private fun follow(m: JSONObject) {
        val p = player ?: return
        m.optJSONArray("items")?.let { a -> gotItems = (0 until a.length()).mapNotNull { a.optJSONObject(it)?.let(::item) } }
        if (gotItems.isEmpty()) return
        val index = m.optInt("index").coerceIn(gotItems.indices)
        val playing = m.optBoolean("playing")
        val pos = expectedPos(m.optLong("pos"), m.optLong("at"), playing, now())
        val mine = (0 until p.mediaItemCount).map { p.getMediaItemAt(it).mediaId }
        when (plan(mine, gotItems.map { it.mediaId }, p.currentMediaItemIndex, p.currentPosition, index, pos)) {
            Plan.REPLACE -> { p.setMediaItems(gotItems, index, pos); p.prepare() }
            Plan.SEEK -> {
                // a song that failed stops the player, and a seek alone doesn't start it. The same song only gets another try when the connection was the trouble
                val again = p.playbackState == Player.STATE_IDLE && (p.currentMediaItemIndex != index || p.playerError?.let(Downloads::isOffline) == true)
                p.seekTo(index, pos)
                if (again) p.prepare()
            }
            Plan.KEEP -> {}
        }
        // only when the host's own play/pause changes: a guest paused here (headphones unplugged, sleep timer) stays paused
        if (playing != hostPlaying) p.playWhenReady = playing
        hostPlaying = playing
    }

    enum class Plan { KEEP, SEEK, REPLACE }

    /** What a guest's player must do to match the host's queue, song and position. */
    fun plan(mine: List<String>, theirs: List<String>, myIndex: Int, myPos: Long, index: Int, pos: Long) = when {
        mine != theirs -> Plan.REPLACE
        myIndex != index || abs(myPos - pos) > DRIFT_MS -> Plan.SEEK
        else -> Plan.KEEP
    }

    /** The part of a long queue that is sent: the block of [BLOCK] songs around the current one. Fixed blocks, so it changes once in [BLOCK] songs, not at every song. */
    fun block(index: Int, count: Int): IntRange { val from = index / BLOCK * BLOCK; return from until minOf(from + BLOCK, count) }

    /** Called every second by the player service. */
    fun tick() {
        val w = ws ?: return
        if (System.currentTimeMillis() - lastPing > 15_000) ping(w)
        if (role != Role.HOST || code == null) return
        val p = player ?: return
        val block = block(p.currentMediaItemIndex, p.mediaItemCount)
        val queue = block.map { p.getMediaItemAt(it).mediaId }
        if (queue.isEmpty()) return
        val index = p.currentMediaItemIndex - block.first
        val playing = p.playWhenReady
        val pos = p.currentPosition
        val t = now()
        val predicted = expectedPos(sentPos, sentAt, sentPlaying, t)
        val changed = queue != sentQueue || index != sentIndex || playing != sentPlaying || abs(pos - predicted) > 1000
        if (!changed && t - sentAt < 5000) return
        val msg = JSONObject().put("t", "state").put("index", index).put("pos", pos).put("playing", playing).put("at", t)
        if (queue != sentQueue) msg.put("items", JSONArray(block.map { i ->
            val item = p.getMediaItemAt(i)
            JSONObject().put("url", item.mediaId).put("title", item.mediaMetadata.title?.toString() ?: "")
                .put("artist", item.mediaMetadata.artist?.toString() ?: "").put("thumb", item.mediaMetadata.artworkUri?.toString() ?: "")
        }))
        if (!w.send(msg.toString())) return
        sentQueue = queue; sentIndex = index; sentPlaying = playing; sentPos = pos; sentAt = t
    }

    /** Guest: a song chosen here goes to the host's queue instead. */
    fun add(song: Song, next: Boolean) {
        ws?.send(JSONObject().put("t", "add").put("next", next).put("item", JSONObject()
            .put("url", song.url).put("title", song.title).put("artist", song.artist).put("thumb", song.thumb ?: "")).toString())
    }

    /** A queue item from another phone: only a YouTube watch link plays, and art only from YouTube's image hosts. */
    private fun item(o: JSONObject): MediaItem? {
        val url = o.optString("url").takeIf(::isWatchUrl) ?: return null
        // art loads straight from the URL: only YouTube's image hosts, so another phone can't make this one call a server of its choosing
        val thumb = o.optString("thumb").takeIf(::isArtUrl)
        return Song(o.optString("title").take(300), o.optString("artist").take(300), url, thumb, 0).toMediaItem()
    }

    private const val CONNECTING = "Connecting…"
    private const val RECONNECTING = "Connection lost. Coming back…"
    private val RETRY_MS = longArrayOf(1000, 2000, 4000, 6000, 8000)
    // exact hosts: other googleusercontent.com names serve files anyone can upload
    private val art = Regex("""https://(i\.ytimg\.com|yt3\.ggpht\.com|(yt3|lh[3-6])\.googleusercontent\.com)/[^\s\\]*""")
    private const val DRIFT_MS = 400
    private const val BLOCK = 100
    private const val MAX_QUEUE = 500
    private val watch = Regex("""https://www\.youtube\.com/watch\?v=[A-Za-z0-9_-]{11}""")
    private val token = Regex("""(?:^|[#/=])([A-Za-z0-9_-]{22})$""")
    fun isWatchUrl(url: String) = watch.matches(url)
    fun isArtUrl(url: String) = art.matches(url)

    /** The invite token in a pasted link (https://…/join#TOKEN or kasic://join/TOKEN) or on its own; null if none. */
    fun parseInvite(text: String): String? = token.find(text.trim())?.groupValues?.get(1)

    /** Where the host is now, from where it was at [at] (relay time). */
    fun expectedPos(pos: Long, at: Long, playing: Boolean, now: Long) = if (playing && at > 0) pos + (now - at).coerceAtLeast(0) else pos
}

/** The two-people button: opens the Listen together sheet. A dot under it while in a session. */
@Composable
fun SessionButton() = ToggleIcon(Ic.Together, "Listen together", Session.role != null) { Session.sheetOpen = true }

@Composable
private fun Pill(label: String, primary: Boolean, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    val fill = if (primary) Paper else Bg
    Box(
        modifier.clip(CircleShape).background(if (enabled) fill else Panel).border(1.dp, if (primary && enabled) Paper else Rule, CircleShape)
            .clickable(enabled, onClick = onClick).padding(horizontal = 18.dp, vertical = 12.dp),
        Alignment.Center,
    ) { Text(label, color = if (primary && enabled) Bg else if (enabled) Paper else Dim, fontWeight = FontWeight.Bold, fontSize = 15.sp, maxLines = 1) }
}

@Composable
private fun Label(text: String) =
    Text(text, Modifier.padding(top = 22.dp, bottom = 6.dp), color = Dim, fontWeight = FontWeight.Medium, style = MaterialTheme.typography.bodySmall)

/** One person in the session: their name, and what the host can do about them. */
@Composable
private fun PersonRow(name: String, actions: @Composable () -> Unit) =
    Row(Modifier.fillMaxWidth().padding(vertical = 6.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Box(Modifier.size(34.dp).clip(CircleShape).background(Bg), Alignment.Center) {
            Text(name.take(1).uppercase(), color = Paper, fontWeight = FontWeight.Bold)
        }
        Text(name, Modifier.weight(1f).padding(start = 4.dp), color = Paper, maxLines = 1, overflow = TextOverflow.Ellipsis)
        actions()
    }

@Composable
private fun Field(value: String, onChange: (String) -> Unit, hint: String, modifier: Modifier, ime: ImeAction, onDone: () -> Unit = {}) =
    BasicTextField(
        value, onChange, modifier.clip(CircleShape).background(Bg).padding(horizontal = 16.dp, vertical = 13.dp),
        textStyle = MaterialTheme.typography.bodyLarge.copy(color = Paper), singleLine = true, cursorBrush = SolidColor(Paper),
        keyboardOptions = KeyboardOptions(imeAction = ime), keyboardActions = KeyboardActions(onGo = { onDone() }),
        decorationBox = { field -> Box { if (value.isEmpty()) Text(hint, style = MaterialTheme.typography.bodyLarge.copy(color = Dim), maxLines = 1); field() } },
    )

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionSheet() {
    val context = LocalContext.current
    val clipboard = LocalClipboardManager.current
    var typed by remember(Session.invite) { mutableStateOf(Session.invite ?: "") }
    val found = Session.parseInvite(typed)
    LaunchedEffect(found) { found?.let(Session::peek) }
    val ended = found != null && Session.isEnded(found)
    val token = found.takeUnless { ended }
    // open all the way: half a sheet hides the buttons that matter
    val state = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    ModalBottomSheet({ Session.sheetOpen = false }, sheetState = state, containerColor = Panel, shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), dragHandle = {
        Box(Modifier.padding(vertical = 10.dp).size(36.dp, 4.dp).background(Rule, CircleShape))
    }) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 20.dp).navigationBarsPadding()) {
            Text("Listen together", color = Paper, fontWeight = FontWeight.ExtraBold, fontSize = 24.sp)
            val sub = when {
                Session.role == Session.Role.HOST -> if (Session.guests.isEmpty()) "You're hosting. Share the link to bring friends in." else "You're hosting · ${Session.guests.size} listening"
                Session.waitingRoom -> "Waiting for the host to let you in…"
                Session.role == Session.Role.GUEST && Session.code != null -> "You're listening along. Songs you pick go to the host's queue, and the host controls play and pause."
                Session.role != null -> "Connecting…"
                Session.invite != null && !ended -> "A friend invited you to listen along. Ask to join, and they'll let you in."
                else -> "Hear the same song at the same moment as your friends. Every phone plays the music itself, so it sounds as good as on your own."
            }
            Text(sub, Modifier.padding(top = 4.dp), color = Dim, style = MaterialTheme.typography.bodyMedium)
            Session.status?.takeIf { Session.role == null || it != "Connecting…" }?.let {
                Text(it, Modifier.padding(top = 12.dp).fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(Bg).padding(12.dp), color = Paper, style = MaterialTheme.typography.bodyMedium)
            }
            Spacer(Modifier.height(18.dp))

            when (Session.role) {
                null -> {
                    var name by remember { mutableStateOf(Session.joinName()) }
                    val joinNow = { token?.let { Session.join(it, name) } }
                    // an invite already in hand comes first; otherwise starting one does
                    if (token == null) Pill("Start a session", primary = true, Modifier.fillMaxWidth()) { Session.host() }
                    Label(if (token != null && Session.invite != null) "You've been invited" else "Got an invite?")
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Field(typed, { typed = it }, "Paste the invite link", Modifier.weight(1f), ImeAction.Next)
                        if (typed.isEmpty()) Pill("Paste", primary = false) { typed = clipboard.getText()?.text ?: "" }
                    }
                    if (typed.isNotEmpty() && token == null) Text(if (ended) "This invite has expired: the session has ended. Ask for a new one." else "That doesn't look like a Kasic invite link", Modifier.padding(top = 6.dp, start = 16.dp), color = Dim, style = MaterialTheme.typography.bodySmall)
                    if (token != null) {
                        Label("Join as")
                        Field(name, { name = it.take(40) }, "Your name", Modifier.fillMaxWidth(), ImeAction.Go) { joinNow() }
                        Text("The host sees this name before letting you in", Modifier.padding(top = 6.dp, start = 16.dp), color = Dim, style = MaterialTheme.typography.bodySmall)
                    }
                    Spacer(Modifier.height(12.dp))
                    Pill("Join", primary = token != null, Modifier.fillMaxWidth(), enabled = token != null && name.isNotBlank()) { joinNow() }
                    if (token != null) {
                        Spacer(Modifier.height(8.dp))
                        Pill("Start my own session instead", primary = false, Modifier.fillMaxWidth()) { Session.host() }
                    }
                }

                Session.Role.HOST -> {
                    val link = Session.link()
                    Text(link ?: "Making your invite link…", Modifier.fillMaxWidth().padding(bottom = 10.dp).clip(RoundedCornerShape(10.dp)).background(Bg).padding(horizontal = 14.dp, vertical = 12.dp),
                        color = if (link != null) Paper else Dim, style = Numeral.copy(fontSize = 13.sp), maxLines = 1, overflow = TextOverflow.Ellipsis)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        Pill("Share invite", primary = true, Modifier.weight(1f), enabled = link != null) {
                            context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain")
                                .putExtra(Intent.EXTRA_TEXT, "Listen with me on Kasic 🎧 $link"), null))
                        }
                        Pill("Copy link", primary = false, Modifier.weight(1f), enabled = link != null) {
                            link?.let { clipboard.setText(AnnotatedString(it)); android.widget.Toast.makeText(context, "Link copied", android.widget.Toast.LENGTH_SHORT).show() }
                        }
                    }
                    Row(Modifier.fillMaxWidth().padding(top = 18.dp).clip(RoundedCornerShape(12.dp)).background(Bg).clickable { Session.setApproval(!Session.approve) }.padding(14.dp),
                        verticalAlignment = Alignment.CenterVertically) {
                        Column(Modifier.weight(1f)) {
                            Text("Ask before letting people in", color = Paper, fontWeight = FontWeight.Medium)
                            Text(if (Session.approve) "You choose who joins, even if the link gets around" else "Anyone with the link joins right away",
                                color = Dim, style = MaterialTheme.typography.bodySmall)
                        }
                        Switch(Session.approve, Session::setApproval, Modifier.padding(start = 12.dp), colors = SwitchDefaults.colors(
                            checkedThumbColor = Bg, checkedTrackColor = Paper, uncheckedThumbColor = Dim, uncheckedTrackColor = Panel, uncheckedBorderColor = Rule))
                    }
                    if (Session.waiting.isNotEmpty()) {
                        Label("Wants to join")
                        Session.waiting.forEach { p ->
                            PersonRow(p.name) {
                                Pill("Deny", primary = false) { Session.admit(p, false) }
                                Pill("Allow", primary = true) { Session.admit(p, true) }
                            }
                        }
                    }
                    Label(if (Session.guests.isEmpty()) "Nobody's listening yet" else "Listening")
                    Session.guests.forEach { p -> PersonRow(p.name) { Pill("Remove", primary = false) { Session.remove(p) } } }
                    HorizontalDivider(Modifier.padding(vertical = 14.dp), color = Rule)
                    Pill("End session", primary = false, Modifier.fillMaxWidth()) { Session.leave() }
                }

                Session.Role.GUEST -> Pill(if (Session.waitingRoom || Session.code == null) "Cancel" else "Leave session", primary = false, Modifier.fillMaxWidth()) { Session.leave() }
            }
        }
    }
}
