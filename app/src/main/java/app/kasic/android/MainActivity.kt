package app.kasic.android

import android.Manifest
import android.content.Intent
import android.content.ComponentName
import android.os.Build
import android.os.Bundle
import androidx.compose.ui.text.drawText
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.draw.drawBehind
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.*
import androidx.compose.animation.expandVertically
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.shrinkVertically
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsDraggedAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.animation.slideInVertically
import androidx.compose.animation.slideOutVertically
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.zIndex
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.media3.common.MediaItem
import androidx.media3.common.MediaMetadata
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.session.MediaController
import androidx.media3.session.SessionToken
import coil.compose.AsyncImage
import com.google.common.util.concurrent.ListenableFuture
import com.google.common.util.concurrent.MoreExecutors
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class MainActivity : ComponentActivity() {
    private var controller by mutableStateOf<MediaController?>(null)
    private var connecting: ListenableFuture<MediaController>? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        Account.init(this)
        if (Build.VERSION.SDK_INT >= 33) requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), 0)
        ThemeSetting.init(this)
        setContent { KasicTheme { Surface(color = Bg, contentColor = Paper) { App(controller); if (Session.sheetOpen) SessionSheet() } } }
        if (savedInstanceState == null) openInvite(intent) // not again when Android rebuilds the screen
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        openInvite(intent)
    }

    /** kasic://join/TOKEN, from the invite page: show the Listen together sheet with it filled in. */
    private fun openInvite(intent: Intent?) {
        val token = intent?.data?.takeIf { it.scheme == "kasic" && it.host == "join" }?.let { Session.parseInvite(it.toString()) } ?: return
        if (Session.role == null) Session.invite = token
        Session.sheetOpen = true
    }

    override fun onStart() {
        super.onStart()
        val future = MediaController.Builder(this, SessionToken(this, ComponentName(this, PlaybackService::class.java))).buildAsync()
        connecting = future
        future.addListener({ if (connecting == future) controller = runCatching { future.get() }.getOrNull() }, MoreExecutors.directExecutor())
    }

    override fun onStop() {
        // also drops a connection that is still being made
        val future = connecting
        connecting = null; controller = null
        future?.let(MediaController::releaseFuture)
        super.onStop()
    }
}

fun Song.toMediaItem(): MediaItem = MediaItem.Builder().setMediaId(url).setUri(url)
    .setMediaMetadata(MediaMetadata.Builder().setTitle(title).setArtist(artist).setArtworkUri(thumb?.toUri()).build())
    .build()

/** What the screens show about the player, re-read a few times a second. */
data class Now(
    val id: String?, val meta: MediaMetadata, val playing: Boolean, val buffering: Boolean,
    val pos: Long, val dur: Long, val repeat: Int, val index: Int, val count: Int,
)

private fun MediaController.now() = Now(
    currentMediaItem?.mediaId, mediaMetadata, isPlaying, playbackState == Player.STATE_BUFFERING,
    currentPosition, duration.coerceAtLeast(0), repeatMode, currentMediaItemIndex, mediaItemCount,
)

/**
 * Puts the songs after this one in a random order. Not the player's shuffle mode, which hides its order:
 * this way Up next, "Play next" and the phones listening along all agree on what follows.
 */
private fun MediaController.shuffleUpNext() {
    val from = currentMediaItemIndex + 1
    // a controller's copy of the queue comes without the links: the media id is the link
    if (from < mediaItemCount) replaceMediaItems(from, mediaItemCount, (from until mediaItemCount).map { i -> getMediaItemAt(i).let { it.buildUpon().setUri(it.mediaId).build() } }.shuffled())
}

/** What a screen can ask the app to do. */
class Actions(val play: (List<Song>, Int) -> Unit, val open: (Target) -> Unit, val signIn: () -> Unit, val queue: (Song, Boolean) -> Unit = { _, _ -> }, val say: (String) -> Unit = {})

val LocalNowId = compositionLocalOf<String?> { null }
val LocalPlaying = compositionLocalOf { false }
val LocalActions = compositionLocalOf<Actions?> { null }

@Composable
fun App(controller: MediaController?) {
    val scope = rememberCoroutineScope()
    var tab by remember { mutableIntStateOf(0) }
    val stack = remember { mutableStateListOf<Target>() }
    var now by remember { mutableStateOf<Now?>(null) }
    var expanded by remember { mutableStateOf(false) }
    var signingIn by remember { mutableStateOf(false) }
    var signedIn by remember { mutableStateOf(Account.signedIn) }
    var account by remember { mutableStateOf<AccountInfo?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var status by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(status) { if (status != null) { delay(2500); status = null } }
    val context = LocalContext.current
    var update by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(Unit) { update = withContext(Dispatchers.IO) { newerVersion(context) } }
    var whatsNew by remember { mutableStateOf(justUpdated(context)) }
    val search = remember { SearchState() }

    LaunchedEffect(controller) {
        while (controller != null) {
            now = controller.now().takeIf { controller.mediaItemCount > 0 }
            if (now?.playing == true) error = null
            delay(300)
        }
    }
    DisposableEffect(controller) {
        val listener = object : Player.Listener {
            override fun onPlayerError(e: PlaybackException) { error = friendly(e.cause?.message ?: e.message ?: "") }
        }
        controller?.addListener(listener)
        onDispose { controller?.removeListener(listener) }
    }
    LaunchedEffect(signedIn) {
        Likes.send()
        account = if (signedIn) withContext(Dispatchers.IO) { runCatching { InnerTube.account() }.getOrNull() } else null
        Session.myName = account?.name?.takeIf { it.isNotBlank() }
    }
    val n = now

    val actions = remember(controller) {
        Actions(
            // in someone else's session, a song picked here goes to the host's queue
            play = { songs, i -> error = null; if (Session.listening) { Session.add(songs[i], true); status = "Sent to the session: ${songs[i].title}" } else controller?.run { setMediaItems(songs.map { it.toMediaItem() }, i, 0); prepare(); play() } },
            open = { stack.add(it) },
            signIn = { signingIn = true },
            queue = { song, next ->
                if (Session.listening) { Session.add(song, next); status = "Sent to the session: ${song.title}" } else controller?.run {
                    // nothing playing yet: queueing a song just starts it
                    if (mediaItemCount == 0) { setMediaItem(song.toMediaItem()); prepare(); play() }
                    else addMediaItem(if (next) currentMediaItemIndex + 1 else mediaItemCount, song.toMediaItem())
                    status = if (next) "Plays next: ${song.title}" else "Added to queue: ${song.title}"
                }
            },
            say = { status = it },
        )
    }

    BackHandler(expanded || stack.isNotEmpty() || signingIn) {
        when {
            signingIn -> signingIn = false
            expanded -> expanded = false
            else -> stack.removeAt(stack.lastIndex)
        }
    }

    CompositionLocalProvider(LocalNowId provides n?.id, LocalPlaying provides (n?.playing == true), LocalActions provides actions) {
        // held sideways, nothing goes under the camera
        Box(Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.displayCutout.only(WindowInsetsSides.Horizontal))) {
            Scaffold(
                containerColor = Bg,
                bottomBar = {
                    Column(Modifier.background(Bg).navigationBarsPadding()) {
                        AnimatedVisibility(n != null && controller != null, enter = expandVertically(tween(280)) + fadeIn(tween(280)), exit = shrinkVertically(tween(200)) + fadeOut(tween(200))) {
                            if (n != null && controller != null) MiniPlayer(n, controller) { expanded = true }
                        }
                        HorizontalDivider(thickness = 1.dp, color = Rule)
                        TabBar(if (stack.isEmpty()) tab else -1) { i -> tab = i; stack.clear() }
                    }
                },
            ) { pad ->
                Box(Modifier.padding(pad).fillMaxSize()) {
                    val top = stack.lastOrNull()
                    if (top != null) key(top, signedIn) { BrowseScreen(top, actions) { stack.removeAt(stack.lastIndex) } }
                    else when (tab) {
                        0 -> HomeScreen(actions, account, signedIn) { tab = 3 }
                        1 -> ExploreScreen(actions, signedIn)
                        2 -> SearchScreen(search, actions, scope)
                        else -> LibraryScreen(actions, signedIn, account) { Account.signOut(); Pages.cache.clear(); signedIn = false }
                    }
                    // messages float above the player instead of pushing the screen up
                    Column(Modifier.align(Alignment.BottomCenter).padding(horizontal = 12.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        error?.let { e ->
                            Row(Modifier.fillMaxWidth().shadow(6.dp, RoundedCornerShape(12.dp)).background(Panel, RoundedCornerShape(12.dp)).padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Text("Couldn't play this song", color = Paper, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyMedium)
                                    Text(e, color = Dim, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                }
                                TextButton({ error = null; controller?.run { seekToNext(); prepare(); play() } }) { Text("Skip", color = Paper, fontWeight = FontWeight.Bold) }
                                IconButton({ error = null }) { Ico(Ic.Close, "Dismiss", Modifier.size(18.dp), tint = Dim) }
                            }
                        }
                        update?.let { v ->
                            Row(Modifier.fillMaxWidth().shadow(6.dp, RoundedCornerShape(12.dp)).background(Panel, RoundedCornerShape(12.dp)).padding(start = 14.dp, end = 4.dp, top = 6.dp, bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                                Column(Modifier.weight(1f)) {
                                    Text("Kasic $v is out", color = Paper, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyMedium)
                                    Text("Install it over this one, your songs stay", color = Dim, style = MaterialTheme.typography.bodySmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
                                }
                                TextButton({ update = null; context.startActivity(Intent(Intent.ACTION_VIEW, "${Session.SITE}/#download".toUri())) }) { Text("Get it", color = Paper, fontWeight = FontWeight.Bold) }
                                IconButton({ update = null }) { Ico(Ic.Close, "Dismiss", Modifier.size(18.dp), tint = Dim) }
                            }
                        }
                        AnimatedVisibility(status != null, enter = fadeIn(tween(180)), exit = fadeOut(tween(180))) {
                            Text(status ?: "", Modifier.fillMaxWidth().shadow(6.dp, RoundedCornerShape(12.dp)).background(Panel, RoundedCornerShape(12.dp)).padding(horizontal = 14.dp, vertical = 12.dp),
                                color = Paper, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                    }
                }
            }

            AnimatedVisibility(expanded && n != null && controller != null, enter = slideInVertically { it }, exit = slideOutVertically { it }) {
                if (n != null && controller != null) FullPlayer(n, controller) { expanded = false }
            }

            whatsNew?.let { v -> WhatsNew(v) { whatsNew = null } }

            if (signingIn) SignInScreen { ok ->
                signingIn = false
                if (ok) { Pages.cache.clear(); signedIn = true; scope.launch { tab = 0 } }
            }
        }
    }
}

/** A play failure in plain words; YouTube's own message is technical. */
internal fun friendly(raw: String) = when {
    // first: YouTube words it "Sign in to confirm your age"
    "your age" in raw || "age-restricted" in raw.lowercase() -> "This song is age-restricted on YouTube."
    "not a bot" in raw || "Sign in to confirm" in raw -> "YouTube wants to check this isn't a bot. Try again in a few minutes."
    "403" in raw -> "YouTube refused the stream. Skip, or try it again."
    "nable to resolve host" in raw || "network" in raw.lowercase() || "timeout" in raw.lowercase() -> "No connection. Downloaded songs still play."
    "unavailable" in raw.lowercase() || "not available" in raw.lowercase() -> "This song isn't available."
    else -> "Something went wrong loading it."
}

/** Four tabs, no pill: the current one is in full ink with a filled icon, the rest step back. */
@Composable
private fun TabBar(selected: Int, onSelect: (Int) -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp).height(IntrinsicSize.Min)) {
        listOf(
            Triple("Home", Ic.HomeFill, Ic.Home),
            Triple("Explore", Ic.ExploreFill, Ic.Explore),
            Triple("Search", Ic.SearchFill, Ic.Search),
            Triple("Library", Ic.LibraryFill, Ic.Library),
        ).forEachIndexed { i, (label, on, off) ->
            val sel = i == selected
            Column(
                Modifier.weight(1f).fillMaxHeight().selectable(sel, interactionSource = null, indication = null, role = Role.Tab) { onSelect(i) },
                Arrangement.Center, Alignment.CenterHorizontally,
            ) {
                Ico(if (sel) on else off, null, Modifier.size(24.dp), tint = if (sel) Paper else Dim)
                Text(label, Modifier.padding(top = 2.dp), maxLines = 1, fontSize = 10.sp, color = if (sel) Paper else Dim, fontWeight = FontWeight.Medium)
            }
        }
    }
}

@Composable
fun Art(uri: Any?, modifier: Modifier, corner: Int = 6) {
    Box(modifier.clip(RoundedCornerShape(corner.dp)).background(Panel), Alignment.Center) {
        Ico(Ic.Note, null, tint = Rule)
        AsyncImage(uri, null, Modifier.fillMaxSize(), contentScale = ContentScale.Crop)
    }
}

/** A song as a tracklist line: its number in mono, cover, title and artist, and its length. */
@Composable
fun SongRow(song: Song, number: Int? = null, onClick: () -> Unit) {
    val current = song.url == LocalNowId.current
    var menu by remember { mutableStateOf(false) }
    Row(Modifier.fillMaxWidth().combinedClickable(onLongClick = { menu = true }, onClick = onClick).padding(start = 16.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        if (number != null) Box(Modifier.width(30.dp)) {
            if (current) EqBars(LocalPlaying.current)
            else Text("%02d".format(number), style = Numeral)
        }
        Art(song.thumb, Modifier.size(48.dp))
        Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
            Text(song.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Paper, fontWeight = if (current) FontWeight.ExtraBold else FontWeight.Medium)
            Text(song.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = Dim)
        }
        if (song.seconds > 0) Text(time(song.seconds * 1000), style = Numeral)
        Box {
            IconButton({ menu = true }) { Ico(Ic.More, "More for ${song.title}", Modifier.size(20.dp), tint = Dim) }
            SongMenu(song, menu) { menu = false }
        }
    }
}

/** Play next / Add to queue / Like, for one song: a sheet from the bottom, from its menu button or a long press. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SongMenu(song: Song, open: Boolean, close: () -> Unit) {
    val actions = LocalActions.current ?: return
    if (!open) return
    LaunchedEffect(song.url) { withContext(Dispatchers.IO) { Likes.sync(song.url) } }
    val liked = Likes.isLiked(song.url)
    val saved = Downloads.isSaved(song.url)
    val loading = Downloads.progress[song.url]
    ModalBottomSheet(close, containerColor = Panel, shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), dragHandle = {
        Box(Modifier.padding(vertical = 10.dp).size(36.dp, 4.dp).background(Rule, CircleShape))
    }) { Column(Modifier.verticalScroll(rememberScrollState())) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Art(song.thumb, Modifier.size(52.dp))
            Column(Modifier.weight(1f).padding(start = 14.dp)) {
                Text(song.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Paper, fontWeight = FontWeight.Bold)
                Text(song.artist, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
            }
        }
        HorizontalDivider(Modifier.padding(top = 8.dp), color = Rule)
        @Composable fun Choice(icon: Int, label: String, onClick: () -> Unit) =
            Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 20.dp, vertical = 16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(label, Modifier.weight(1f), color = Paper, fontSize = 17.sp)
                Ico(icon, null, Modifier.size(22.dp), tint = Paper)
            }
        Choice(Ic.Next, "Play next") { actions.queue(song, true); close() }
        Choice(Ic.Queue, "Add to queue") { actions.queue(song, false); close() }
        Choice(if (liked) Ic.Heart else Ic.HeartLine, if (liked) "Remove from Liked songs" else "Like") {
            Likes.toggle(song.url, actions.say)
            close()
        }
        when {
            loading != null -> Choice(Ic.Download, "Downloading… ${(loading * 100).toInt()}%") {}
            saved -> Choice(Ic.Downloaded, "Remove download") { Downloads.remove(song.url); actions.say("Removed: ${song.title}"); close() }
            else -> Choice(Ic.Download, "Download") { Downloads.download(song, actions.say); actions.say("Downloading: ${song.title}"); close() }
        }
        Spacer(Modifier.navigationBarsPadding().height(12.dp))
    } }
}

@Composable
fun MiniPlayer(n: Now, c: MediaController, onOpen: () -> Unit) {
    // a rounded card floating over the tab bar
    val ink = Paper
    Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp).shadow(8.dp, RoundedCornerShape(14.dp)).clip(RoundedCornerShape(14.dp)).background(Panel).clickable(onClick = onOpen)) {
        Row(Modifier.padding(start = 8.dp, end = 4.dp, top = 8.dp, bottom = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            Art(n.meta.artworkUri, Modifier.size(42.dp))
            Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                Text(n.meta.title?.toString() ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Bold, color = ink)
                Text(n.meta.artist?.toString() ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, color = ink.copy(alpha = 0.7f))
            }
            if (n.buffering) CircularProgressIndicator(Modifier.size(40.dp).padding(10.dp), color = ink, strokeWidth = 2.dp)
            else IconButton({ if (n.playing) c.pause() else c.play() }) { Ico(if (n.playing) Ic.Pause else Ic.Play, if (n.playing) "Pause" else "Play", Modifier.size(24.dp), tint = ink) }
            IconButton({ c.seekToNext() }) { Ico(Ic.Next, "Next", Modifier.size(22.dp), tint = ink) }
        }
        // progress along the slab's bottom edge
        Box(Modifier.fillMaxWidth().height(2.dp).background(ink.copy(alpha = 0.2f))) {
            Box(Modifier.fillMaxWidth(smoothProgress(n)).fillMaxHeight().background(ink))
        }
    }
}

private enum class PlayerPanel { ART, LYRICS, QUEUE }

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun FullPlayer(n: Now, c: MediaController, onClose: () -> Unit) {
    val context = LocalContext.current
    var dragging by remember { mutableStateOf<Float?>(null) }
    var panel by remember { mutableStateOf(PlayerPanel.ART) }
    var sleepMenu by remember { mutableStateOf(false) }
    n.id?.let { id -> LaunchedEffect(id) { withContext(Dispatchers.IO) { Likes.sync(id) } } }
    // swipe: down closes the player, sideways on the cover changes the song
    var pull by remember { mutableFloatStateOf(0f) }
    val shown by animateFloatAsState(pull, if (pull == 0f) tween(220) else snap(), label = "pull")
    val swipe = Modifier.pointerInput(Unit) {
        var dx = 0f; var dy = 0f
        detectDragGestures(
            onDragStart = { dx = 0f; dy = 0f },
            onDragEnd = {
                when {
                    dy > 220 && dy > kotlin.math.abs(dx) -> onClose()
                    panel == PlayerPanel.ART && dx < -160 && kotlin.math.abs(dx) > dy -> c.seekToNext()
                    panel == PlayerPanel.ART && dx > 160 && dx > kotlin.math.abs(dy) -> c.seekToPrevious()
                }
                pull = 0f
            },
            onDragCancel = { pull = 0f },
        ) { _, d -> dx += d.x; dy += d.y; pull = dy.coerceAtLeast(0f) }
    }
    Column(
        Modifier.fillMaxSize()
            .graphicsLayer { translationY = shown }
            .background(Bg)
            .clickable(enabled = false) {}
            .systemBarsPadding().padding(horizontal = 20.dp),
    ) {
        Row(Modifier.fillMaxWidth().then(swipe).padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(onClose, Modifier.offset(x = (-12).dp)) { Ico(Ic.Down, "Close", Modifier.size(26.dp), tint = Paper) }
            Spacer(Modifier.weight(1f))
            // where this song sits in the queue, like a side's track number
            if (n.count > 1) Text("%02d / %02d".format(n.index + 1, n.count), style = Numeral.copy(color = Paper))
            SessionButton()
            Box {
                ToggleIcon(Ic.Moon, "Sleep timer", Sleep.on) { sleepMenu = true }
                DropdownMenu(sleepMenu, { sleepMenu = false }, containerColor = Panel) {
                    Sleep.at?.let { at -> Text("Stops in ${((at - System.currentTimeMillis()) / 60_000 + 1)} min", Modifier.padding(horizontal = 16.dp, vertical = 8.dp), color = Dim, style = MaterialTheme.typography.bodySmall) }
                    listOf(15, 30, 45, 60).forEach { m ->
                        DropdownMenuItem({ Text("$m minutes", color = Paper) }, { Sleep.afterSong = false; Sleep.at = System.currentTimeMillis() + m * 60_000L; sleepMenu = false })
                    }
                    DropdownMenuItem({ Text("End of this song", color = Paper) }, { Sleep.at = null; Sleep.afterSong = true; sleepMenu = false })
                    if (Sleep.on) DropdownMenuItem({ Text("Turn off", color = Paper) }, { Sleep.at = null; Sleep.afterSong = false; sleepMenu = false })
                }
            }
        }
        @Composable fun Shown(modifier: Modifier) = Box(modifier.then(if (panel == PlayerPanel.ART) swipe else Modifier), Alignment.Center) {
            when (panel) {
                PlayerPanel.ART -> {
                    // a paused record sits back a little; playing, it comes forward
                    val scale by animateFloatAsState(if (n.playing || n.buffering) 1f else 0.86f, tween(450, easing = FastOutSlowInEasing), label = "cover")
                    Crossfade(n.meta.artworkUri, animationSpec = tween(400), label = "art") { uri ->
                        Art(uri, Modifier.aspectRatio(1f).graphicsLayer { scaleX = scale; scaleY = scale }.shadow(16.dp, RoundedCornerShape(12.dp)), 12)
                    }
                }
                PlayerPanel.LYRICS -> LyricsView(n, c)
                PlayerPanel.QUEUE -> QueueView(n, c)
            }
        }
        @Composable fun Controls() {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Column(Modifier.weight(1f)) {
                Crossfade(n.meta.title?.toString() ?: "", animationSpec = tween(300), label = "title") { t -> Text(t, style = Display.copy(fontSize = 24.sp, lineHeight = 28.sp, letterSpacing = (-0.3).sp), maxLines = 1, overflow = TextOverflow.Ellipsis) }
                Text(n.meta.artist?.toString() ?: "", Modifier.padding(top = 2.dp), color = Dim, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
            n.id?.let { url ->
                val liked = Likes.isLiked(url)
                IconButton({ Likes.toggle(url) { e -> context.mainExecutor.execute { android.widget.Toast.makeText(context, e, android.widget.Toast.LENGTH_SHORT).show() } } }) { Ico(if (liked) Ic.Heart else Ic.HeartLine, if (liked) "Unlike" else "Like", Modifier.size(26.dp), tint = Paper) }
            }
        }
        Spacer(Modifier.height(12.dp))
        val fraction = dragging ?: smoothProgress(n)
        Slider(
            value = fraction,
            onValueChange = { dragging = it },
            onValueChangeFinished = { dragging?.let { c.seekTo((it * n.dur).toLong()) }; dragging = null },
            thumb = { Box(Modifier.size(12.dp).background(Paper, CircleShape)) },
            track = {
                Box(Modifier.fillMaxWidth().height(2.dp).background(Paper.copy(alpha = 0.27f))) {
                    Box(Modifier.fillMaxWidth(fraction).fillMaxHeight().background(Paper))
                }
            },
            modifier = Modifier.height(28.dp),
        )
        Row(Modifier.fillMaxWidth()) {
            Text(time(dragging?.let { (it * n.dur).toLong() } ?: n.pos), style = Numeral)
            Spacer(Modifier.weight(1f))
            Text(time(n.dur), style = Numeral)
        }
        Spacer(Modifier.height(12.dp))
        Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween, Alignment.CenterVertically) {
            ToggleIcon(Ic.Shuffle, "Shuffle up next", false) {
                c.shuffleUpNext()
                android.widget.Toast.makeText(context, "Shuffled up next", android.widget.Toast.LENGTH_SHORT).show()
            }
            IconButton({ c.seekToPrevious() }, Modifier.size(56.dp)) { Ico(Ic.Prev, "Previous", Modifier.size(30.dp), tint = Paper) }
            // the one big control: a near-square key, like a deck's play button
            val press = remember { MutableInteractionSource() }
            val pressed by press.collectIsPressedAsState()
            val keyScale by animateFloatAsState(if (pressed) 0.9f else 1f, tween(120), label = "key")
            Box(
                Modifier.size(72.dp).graphicsLayer { scaleX = keyScale; scaleY = keyScale }.clip(RoundedCornerShape(8.dp)).background(Paper)
                    .clickable(press, indication = null, role = Role.Button) { if (n.playing) c.pause() else c.play() },
                Alignment.Center,
            ) {
                if (n.buffering) CircularProgressIndicator(Modifier.size(28.dp), color = Bg, strokeWidth = 2.dp)
                else Ico(if (n.playing) Ic.Pause else Ic.Play, if (n.playing) "Pause" else "Play", Modifier.size(32.dp), tint = Bg)
            }
            IconButton({ c.seekToNext() }, Modifier.size(56.dp)) { Ico(Ic.Next, "Next", Modifier.size(30.dp), tint = Paper) }
            ToggleIcon(if (n.repeat == Player.REPEAT_MODE_ONE) Ic.RepeatOne else Ic.Repeat, "Repeat", n.repeat != Player.REPEAT_MODE_OFF) {
                c.repeatMode = when (n.repeat) {
                    Player.REPEAT_MODE_OFF -> Player.REPEAT_MODE_ALL
                    Player.REPEAT_MODE_ALL -> Player.REPEAT_MODE_ONE
                    else -> Player.REPEAT_MODE_OFF
                }
            }
        }
        Row(Modifier.fillMaxWidth().padding(top = 16.dp, bottom = 8.dp), Arrangement.SpaceBetween) {
            PanelButton(Ic.Queue, "Up next", panel == PlayerPanel.QUEUE) { panel = if (panel == PlayerPanel.QUEUE) PlayerPanel.ART else PlayerPanel.QUEUE }
            PanelButton(Ic.Lyrics, "Lyrics", panel == PlayerPanel.LYRICS) { panel = if (panel == PlayerPanel.LYRICS) PlayerPanel.ART else PlayerPanel.LYRICS }
        }
        }
        // side by side when there's more width than height
        BoxWithConstraints(Modifier.weight(1f)) {
            if (maxWidth > maxHeight) Row(Modifier.fillMaxSize(), Arrangement.spacedBy(24.dp), Alignment.CenterVertically) {
                Shown(Modifier.weight(1f).fillMaxHeight().padding(bottom = 8.dp))
                Column(Modifier.weight(1f).verticalScroll(rememberScrollState())) { Controls() }
            } else Column(Modifier.fillMaxSize()) {
                Shown(Modifier.weight(1f).fillMaxWidth())
                Spacer(Modifier.height(20.dp))
                Controls()
            }
        }
    }
}

@Composable
private fun PanelButton(icon: Int, label: String, on: Boolean, onClick: () -> Unit) {
    Row(Modifier.selectable(on, role = Role.Tab, onClick = onClick).padding(vertical = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Ico(icon, null, Modifier.size(18.dp), tint = if (on) Paper else Dim)
        Text(label, Modifier.padding(start = 8.dp), color = if (on) Paper else Dim, fontWeight = if (on) FontWeight.Bold else FontWeight.Medium)
    }
}

@Composable
fun LyricsView(n: Now, c: MediaController) {
    val title = n.meta.title?.toString() ?: ""
    val artist = n.meta.artist?.toString() ?: ""
    val videoId = n.id?.let { runCatching { it.toUri().getQueryParameter("v") }.getOrNull() } ?: ""
    var lyrics by remember(n.id) { mutableStateOf<SongLyrics?>(null) }
    var loading by remember(n.id) { mutableStateOf(true) }
    LaunchedEffect(n.id, n.dur > 0) {
        if (n.dur <= 0) return@LaunchedEffect // the length picks the right LRCLIB match, so wait for it
        lyrics = withContext(Dispatchers.IO) { runCatching { Lyrics.fetch(videoId, title, artist, n.dur) }.getOrNull() }
        loading = false
    }
    val l = lyrics
    val uri = LocalUriHandler.current
    val sound = LocalContext.current
    var chords by remember(n.id) { mutableStateOf<List<Chords.At>?>(null) }
    var complete by remember(n.id) { mutableStateOf(false) }
    var listening by remember(n.id) { mutableStateOf(false) }
    val pos by rememberUpdatedState { n.pos }
    LaunchedEffect(n.id, ExtraLines.chords) {
        val url = n.id
        if (!ExtraLines.chords || complete || url == null) return@LaunchedEffect
        listening = true
        val heard = withContext(Dispatchers.IO) { runCatching {
            val song = Pcm.of(url) { isActive } ?: return@runCatching null
            // the ones needed first, then all of them
            val from = ((pos() / 1000 - 5).coerceAtLeast(0) * song.rate).toInt().coerceAtMost(song.length); val to = (from + 40 * song.rate).coerceAtMost(song.length)
            if (!song.has(0, song.length) && song.await(from, to) { isActive }) { val first = Chords.listen(song, from, to); withContext(Dispatchers.Main) { chords = first } }
            if (song.await(0, song.length) { isActive }) Chords.listen(song) else null
        } }
        listening = false
        chords = heard.getOrElse {
            android.widget.Toast.makeText(sound, "No chords for this song: ${it.message}", android.widget.Toast.LENGTH_SHORT).show(); return@LaunchedEffect
        }
        complete = chords != null
    }
    // as they sound in the key that's chosen
    val shown = chords?.takeIf { ExtraLines.chords }?.let { all -> remember(all, Key.by) { all.map { it.copy(chord = it.chord?.let { c -> Chords.moved(c, Key.by) }) } } }
    when {
        l == null -> Column(Modifier.fillMaxSize()) {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) { SoundSwitches(listening) }
            shown?.let { ChordStrip(it, n.pos) }
            Box(Modifier.fillMaxSize(), Alignment.Center) { if (loading) CircularProgressIndicator(Modifier.size(28.dp), color = Dim, strokeWidth = 2.dp) else Text("No lyrics found for this song.", color = Dim) }
        }
        else -> {
            val current = if (l.synced) l.lines.indexOfLast { it.ms <= n.pos + 300 } else -1
            val list = rememberLazyListState()
            // follow the song, but leave the list alone for a few seconds after the listener scrolls it
            val dragged by list.interactionSource.collectIsDraggedAsState()
            var lastDrag by remember { mutableLongStateOf(0L) }
            LaunchedEffect(dragged) { if (dragged) lastDrag = System.currentTimeMillis() }
            // under each line: Latin letters, then the phone's language
            val context = LocalContext.current
            val (latin, latinBusy) = extra(l, ExtraLines.romanize, "These lyrics are in Latin letters already") { Extras.latin(it) }
            val (meaning, meaningBusy) = extra(l, ExtraLines.translate, "These lyrics are in your language already") { withContext(Dispatchers.IO) { Extras.meaning(it) } }
            Column(Modifier.fillMaxSize()) {
            Row(Modifier.horizontalScroll(rememberScrollState()).padding(top = 4.dp, bottom = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                LineSwitch("Romanize", ExtraLines.romanize, latinBusy) { ExtraLines.romanize = it }
                LineSwitch("Translate", ExtraLines.translate, meaningBusy) {
                    ExtraLines.translate = it
                    if (it) android.widget.Toast.makeText(context, "The lyrics are sent to Unison and Google Translate", android.widget.Toast.LENGTH_SHORT).show()
                }
                SoundSwitches(listening)
            }
            shown?.let { ChordStrip(it, n.pos) }
            LaunchedEffect(current) {
                if (current < 0 || System.currentTimeMillis() - lastDrag < 3000) return@LaunchedEffect
                list.animateScrollToItem(current, -list.layoutInfo.viewportSize.height / 4)
            }
            // lines start at the top; room below lets the last ones still reach the reading spot. Edges fade instead of cutting a line in half.
            LazyColumn(
                Modifier.fillMaxSize()
                    .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
                    .drawWithContent {
                        drawContent()
                        drawRect(Brush.verticalGradient(0f to Color.Transparent, 0.06f to Color.Black, 0.85f to Color.Black, 1f to Color.Transparent), blendMode = BlendMode.DstIn)
                    },
                state = list, contentPadding = PaddingValues(top = 12.dp, bottom = 280.dp),
            ) {
                itemsIndexed(l.lines) { i, line ->
                    val on = !l.synced || i == current
                    val color by animateColorAsState(
                        when { on -> Paper; i < current -> Dim; else -> Paper.copy(alpha = 0.4f) }, tween(350), label = "line",
                    )
                    // the sung line grows to full size; the rest sit back
                    val scale by animateFloatAsState(if (on) 1f else 0.9f, tween(350, easing = FastOutSlowInEasing), label = "lineScale")
                    val interlude = line.text.isBlank() && i == current && l.synced
                    val breathe = if (interlude) rememberInfiniteTransition(label = "breath").animateFloat(0.35f, 1f, infiniteRepeatable(tween(900), RepeatMode.Reverse), label = "b").value else 1f
                    Column(
                        Modifier.fillMaxWidth().clickable(enabled = l.synced) { c.seekTo(line.ms) }.padding(vertical = 8.dp)
                            .graphicsLayer { scaleX = scale; scaleY = scale; alpha = breathe; transformOrigin = TransformOrigin(0f, 0.5f) },
                    ) {
                        // the chords stand above the word they come with
                        val over = if (shown == null || !l.synced) emptyList() else { val end = l.lines.getOrNull(i + 1)?.ms ?: n.dur; Chords.between(shown, line.ms, end).map { Chords.letter(line.text, line.ms, end, it.ms) to Chords.name(it.chord!!) } }
                        var placed by remember { mutableStateOf<androidx.compose.ui.text.TextLayoutResult?>(null) }
                        val measure = androidx.compose.ui.text.rememberTextMeasurer()
                        val small = Display.copy(fontSize = 14.sp, lineHeight = 16.sp, letterSpacing = 0.sp, color = color)
                        val room = if (shown != null && l.synced) 52.sp else 32.sp
                        Text(line.text.ifBlank { "\u2022 \u2022 \u2022" }, Modifier.drawBehind {
                            val p = placed ?: return@drawBehind
                            var free = -1f to -1f // never over the one before: the row's top, and where there's room again
                            over.forEach { (letter, name) ->
                                val at = letter.coerceAtMost(p.layoutInput.text.length)
                                val top = p.getLineTop(p.getLineForOffset(at)); val word = measure.measure(name, small)
                                val x = p.getHorizontalPosition(at, true).let { if (free.first == top) maxOf(it, free.second) else it }
                                free = top to x + word.size.width + 6.dp.toPx()
                                drawText(word, topLeft = Offset(x, top))
                            }
                        }, onTextLayout = { placed = it }, color = color,
                            style = Display.copy(fontSize = 26.sp, lineHeight = room, lineHeightStyle = androidx.compose.ui.text.style.LineHeightStyle(androidx.compose.ui.text.style.LineHeightStyle.Alignment.Bottom, androidx.compose.ui.text.style.LineHeightStyle.Trim.None)))
                        listOf(latin, meaning).forEach { lines ->
                            lines?.getOrNull(i)?.takeIf { it.isNotEmpty() }?.let { Text(it, Modifier.padding(top = 3.dp), style = MaterialTheme.typography.bodyLarge, color = color) }
                        }
                    }
                }
                item {
                    Column(Modifier.padding(top = 10.dp)) {
                        l.credit.forEach { (text, link) ->
                            Text(text, Modifier.clickable { uri.openUri(link) }.padding(vertical = 6.dp), color = Dim,
                                style = Numeral.copy(textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline))
                        }
                    }
                }
            }
            }
        }
    }
}

/** What [make] adds to each line of [l] while [on], null until it's there, and whether it's being made. Says so when there's nothing to add to a song it was just switched on for. */
@Composable
private fun extra(l: SongLyrics, on: Boolean, nothing: String, make: suspend (List<String>) -> List<String>): Pair<List<String>?, Boolean> {
    val context = LocalContext.current
    var lines by remember(l) { mutableStateOf<List<String>?>(null) }
    var busy by remember(l) { mutableStateOf(false) }
    val before = remember(l) { on } // on already when the song came
    LaunchedEffect(l, on) {
        if (!on || lines != null) return@LaunchedEffect
        val tell = { text: String -> android.widget.Toast.makeText(context, text, android.widget.Toast.LENGTH_SHORT).show() }
        busy = true
        try {
            lines = make(l.lines.map { it.text })
            if (!before && lines!!.all { it.isEmpty() }) tell(nothing)
        } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { tell(e.message ?: "That didn't work") } finally { busy = false }
    }
    return lines.takeIf { on } to busy
}

/** Karaoke and chords: for every song, also without lyrics. */
@Composable
private fun SoundSwitches(listening: Boolean) {
    val context = LocalContext.current
    val tell = { text: String -> android.widget.Toast.makeText(context, text, android.widget.Toast.LENGTH_LONG).show() }
    LineSwitch(Karaoke.progress?.takeIf { it > 0 }?.let { "Karaoke $it%" } ?: "Karaoke", Karaoke.on, Karaoke.progress == 0) {
        if (it) tell(if (Karaoke.installed) "The singer leaves as soon as the next part is ready. Slower phones need longer the first time" else "Karaoke downloads 30 MB once, then works on your phone")
        Karaoke.switch(it, tell)
    }
    LineSwitch("Chords", ExtraLines.chords, ExtraLines.chords && listening) { ExtraLines.chords = it }
    // easier to sing, or to play: with the chords
    KeyStep("\u2212", "Half a tone lower") { Key.move(Key.by - 1) }
    KeyStep(if (Key.by == 0) "Key" else "Key ${"%+d".format(Key.by)}", "The song's own key", Key.by != 0) { Key.move(0) }
    KeyStep("+", "Half a tone higher") { Key.move(Key.by + 1) }
}

@Composable
private fun KeyStep(label: String, does: String, on: Boolean = false, press: () -> Unit) {
    Text(label, Modifier.clip(CircleShape).background(if (on) Paper else Panel).clickable(onClickLabel = does, role = Role.Button, onClick = press).padding(horizontal = 14.dp, vertical = 8.dp),
        color = if (on) Bg else Paper, fontWeight = FontWeight.Bold, fontSize = 13.sp)
}

@Composable
private fun LineSwitch(label: String, on: Boolean, busy: Boolean, set: (Boolean) -> Unit) {
    Text(if (busy) "$label\u2026" else label, Modifier.clip(CircleShape).background(if (on) Paper else Panel).toggleable(on, role = Role.Switch, onValueChange = set).padding(horizontal = 14.dp, vertical = 8.dp),
        color = if (on) Bg else Paper, fontWeight = FontWeight.Bold, fontSize = 13.sp)
}

@Composable
fun QueueView(n: Now, c: MediaController) {
    // played songs leave the list; Previous still finds them
    val from = n.index.coerceAtLeast(0)
    val after = n.count - n.index - 1
    var moving by remember { mutableStateOf<Int?>(null) }
    var offset by remember { mutableFloatStateOf(0f) }
    var rowPx by remember { mutableFloatStateOf(150f) }
    Column(Modifier.fillMaxSize()) {
    Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Up next", Modifier.weight(1f), style = Heading)
        if (after > 0) TextButton({ c.removeMediaItems(n.index + 1, n.count) }) { Text("Clear queue", color = Dim) }
    }
    if (after == 0) Text("Nothing queued after this song. Use a song's \u22EE menu to add one.", Modifier.padding(vertical = 8.dp), color = Dim, style = MaterialTheme.typography.bodySmall)
    LazyColumn(Modifier.fillMaxSize()) {
        items((n.count - from).coerceAtLeast(0)) { row ->
            val i = from + row
            if (i >= c.mediaItemCount) return@items // n is up to 300 ms old: the queue may be shorter by now
            val item = c.getMediaItemAt(i)
            val playing = i == n.index
            Row(Modifier.fillMaxWidth().zIndex(if (moving == i) 1f else 0f).graphicsLayer { if (moving == i) translationY = offset }
                .background(if (moving == i) Panel else Color.Transparent).onSizeChanged { rowPx = it.height.toFloat() }
                .clickable { c.seekTo(i, 0) }.padding(vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.width(34.dp)) {
                    if (playing) EqBars(n.playing)
                    else Text("%02d".format(row), style = Numeral)
                }
                Art(item.mediaMetadata.artworkUri, Modifier.size(42.dp))
                Column(Modifier.weight(1f).padding(horizontal = 12.dp)) {
                    Text(item.mediaMetadata.title?.toString() ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = if (playing) FontWeight.ExtraBold else FontWeight.Normal, color = Paper)
                    Text(item.mediaMetadata.artist?.toString() ?: "", maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
                }
                if (!playing) IconButton({ c.removeMediaItem(i) }) { Ico(Ic.Close, "Remove from queue", Modifier.size(18.dp), tint = Dim) }
                // drag the handle up or down to move the song
                if (!playing) Box(Modifier.size(40.dp).pointerInput(i, n.count) {
                    var dy = 0f
                    detectVerticalDragGestures(onDragStart = { dy = 0f; moving = i }, onDragEnd = {
                        val to = (i + kotlin.math.round(dy / rowPx).toInt()).coerceIn(from + 1, n.count - 1)
                        if (to != i) c.moveMediaItem(i, to)
                        moving = null; offset = 0f
                    }, onDragCancel = { moving = null; offset = 0f }) { _, d -> dy += d; offset = dy }
                }, Alignment.Center) { Ico(Ic.Queue, "Drag to move", Modifier.size(20.dp), tint = Dim) }
            }
        }
    }
    }
}

@Composable
fun ToggleIcon(icon: Int, label: String, on: Boolean, onClick: () -> Unit) {
    // on: full ink with a dot under it, since there is no colour to say it
    IconButton(onClick) {
        Box(contentAlignment = Alignment.Center) {
            Ico(icon, label, tint = if (on) Paper else Dim)
            if (on) Box(Modifier.offset(y = 16.dp).size(4.dp).background(Paper, CircleShape))
        }
    }
}

fun time(ms: Long): String = (ms / 1000).let { "%d:%02d".format(it / 60, it % 60) }

/** Position as a 0..1 fraction that glides between the player's 300 ms updates instead of jumping. */
@Composable
fun smoothProgress(n: Now): Float {
    val target = if (n.dur > 0) (n.pos.toFloat() / n.dur).coerceIn(0f, 1f) else 0f
    return animateFloatAsState(target, if (n.playing) tween(300, easing = LinearEasing) else snap(), label = "progress").value
}

/** "Now playing" mark: three bars that move while the music plays and settle when it's paused. */
@Composable
fun EqBars(playing: Boolean) {
    val t = rememberInfiniteTransition(label = "eq")
    Row(Modifier.size(16.dp).semantics { contentDescription = if (playing) "Playing" else "Paused" }, Arrangement.spacedBy(2.dp), Alignment.Bottom) {
        listOf(520, 380, 640).forEachIndexed { i, ms ->
            val h = if (playing) t.animateFloat(0.25f, 1f, infiniteRepeatable(tween(ms, easing = FastOutSlowInEasing), RepeatMode.Reverse, StartOffset(i * 120)), label = "bar$i").value
                    else listOf(0.45f, 0.7f, 0.35f)[i]
            Box(Modifier.width(3.dp).fillMaxHeight(h).background(Paper, RoundedCornerShape(1.dp)))
        }
    }
}

/** The version name on the site's version.json when it's newer than this install, else null (also when offline). */
private fun newerVersion(context: android.content.Context): String? = runCatching {
    val mine = context.packageManager.getPackageInfo(context.packageName, 0).longVersionCode
    val body = Lyrics.http.newCall(okhttp3.Request.Builder().url("${Session.SITE}/version.json").build()).execute().use { it.body?.string() }
    val latest = org.json.JSONObject(body ?: return null)
    latest.optString("name").takeIf { latest.optLong("code") > mine && it.matches(Regex("""[0-9.]{1,10}""")) }
}.getOrNull()

/** What this version brings, shown once after an update. Rewrite for every release. */
private val NEWS = listOf(
    "Sideways" to "Turn your phone and the player shows the cover, lyrics or queue beside the controls. Covers no longer fill the screen.",
    "Listen together" to "If a song can't play on your phone, the music comes back when the host moves on.",
    "Fixes" to "Without a connection, you can still open your downloads from Library. Songs you liked before signing in keep their heart and go to your account. Lyrics no longer follow the timing of another version. The clock is readable in the light theme, and large text fits. Chords and karaoke no longer download very long mixes.",
)

/** This version's name if the app was updated (not freshly installed) since it last opened, else null. Remembers that it asked. */
private fun justUpdated(context: android.content.Context): String? {
    val info = context.packageManager.getPackageInfo(context.packageName, 0)
    val prefs = context.getSharedPreferences("app", android.content.Context.MODE_PRIVATE)
    val seen = prefs.getLong("seenVersion", -1)
    prefs.edit().putLong("seenVersion", info.longVersionCode).apply()
    // no record yet: a fresh install, or an update from 0.1, which didn't keep one
    val updated = if (seen < 0) info.firstInstallTime != info.lastUpdateTime else seen < info.longVersionCode
    return info.versionName.takeIf { updated }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun WhatsNew(version: String, close: () -> Unit) {
    ModalBottomSheet(close, sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true), containerColor = Panel,
        shape = RoundedCornerShape(topStart = 16.dp, topEnd = 16.dp), dragHandle = {
            Box(Modifier.padding(vertical = 10.dp).size(36.dp, 4.dp).background(Rule, CircleShape))
        }) {
        Column(Modifier.fillMaxWidth().verticalScroll(rememberScrollState()).padding(horizontal = 20.dp).padding(bottom = 20.dp).navigationBarsPadding()) {
            Text("What's new in $version", color = Paper, fontWeight = FontWeight.ExtraBold, fontSize = 24.sp)
            NEWS.forEach { (title, text) ->
                Text(title, Modifier.padding(top = 18.dp), color = Paper, fontWeight = FontWeight.Bold, style = MaterialTheme.typography.bodyLarge)
                Text(text, Modifier.padding(top = 2.dp), color = Dim, style = MaterialTheme.typography.bodyMedium)
            }
            Box(Modifier.padding(top = 24.dp).fillMaxWidth().clip(CircleShape).background(Paper).clickable(onClick = close).padding(vertical = 13.dp), Alignment.Center) {
                Text("Got it", color = Bg, fontWeight = FontWeight.Bold, fontSize = 15.sp)
            }
        }
    }
}
