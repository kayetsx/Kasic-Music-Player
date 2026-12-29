package app.kasic.android

import android.annotation.SuppressLint
import android.webkit.CookieManager
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.selection.selectable
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyHorizontalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.shadow
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import coil.compose.AsyncImage
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Pages already loaded this session, so going back or switching tabs doesn't reload them. */
object Pages {
    val cache = mutableMapOf<Target, Page>()
    /** a page made on the phone (a shelf's full list, Downloads): opened like any other */
    fun local(page: Page): Target = Target("local:" + System.identityHashCode(page)).also { cache[it] = page }
}

/** [head] is what needs no connection: it's there while the page loads, and when it can't. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun PageLoader(target: Target, head: @Composable () -> Unit = {}, content: @Composable (Page, suspend () -> Unit) -> Unit) {
    var attempt by remember(target) { mutableIntStateOf(0) }
    var page by remember(target) { mutableStateOf(Pages.cache[target]) }
    var error by remember(target) { mutableStateOf<String?>(null) }
    var refreshing by remember(target) { mutableStateOf(false) }
    LaunchedEffect(target, attempt) {
        if (page != null && !refreshing) return@LaunchedEffect
        error = null
        runCatching { withContext(Dispatchers.IO) { InnerTube.browse(target) } }
            .onSuccess { Pages.cache[target] = it; page = it }
            .onFailure { if (page == null) error = if (Downloads.isOffline(it)) friendly("network") else it.message ?: "Something went wrong" }
        refreshing = false
    }
    val more: suspend () -> Unit = {
        page?.let { now ->
            val longer = withContext(Dispatchers.IO) { InnerTube.more(now) }
            if (page === now) { Pages.cache[target] = longer; page = longer } // else it was loaded fresh meanwhile
        }
    }
    val p = page
    when {
        // pull down to load the page fresh (pages made on the phone have nothing to reload)
        p != null && !target.browseId.startsWith("local:") -> PullToRefreshBox(refreshing, { refreshing = true; attempt++ }, Modifier.fillMaxSize()) { content(p, more) }
        p != null -> content(p, more)
        error != null -> Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            head()
            Column(Modifier.padding(horizontal = 16.dp, vertical = 24.dp)) {
                Text("Couldn't load this page", style = Heading)
                Text(error!!, Modifier.padding(vertical = 8.dp), color = Dim)
                TextButton({ attempt++ }, contentPadding = PaddingValues(0.dp)) { Text("Load it again", color = Paper, fontWeight = FontWeight.Bold) }
            }
        }
        else -> Column(Modifier.fillMaxSize()) { head(); Box(Modifier.weight(1f)) { Loading() } }
    }
}

@Composable
fun Loading() = Box(Modifier.fillMaxSize(), Alignment.Center) { CircularProgressIndicator(Modifier.size(28.dp), color = Dim, strokeWidth = 2.dp) }

/** A section title on a hairline, like the headings in an album's liner notes. */
@Composable
private fun SectionTitle(text: String, first: Boolean, onMore: (() -> Unit)?) {
    Row(Modifier.padding(top = if (first) 0.dp else 20.dp).fillMaxWidth().then(if (onMore != null) Modifier.clickable(onClick = onMore) else Modifier)
        .padding(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(text, style = Heading, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = false))
        if (onMore != null) Ico(Ic.Right, "See all", Modifier.padding(start = 4.dp).size(18.dp), tint = Dim)
    }
}

/** A shelf's full list: YouTube's own page for it where there is one, else everything the shelf holds, on its own page. */
private fun moreOf(shelf: Shelf, actions: Actions): (() -> Unit)? = when {
    shelf.more != null -> { { actions.open(shelf.more) } }
    shelf.kind == ShelfKind.LIST || shelf.items.size < 3 -> null
    else -> { { actions.open(Pages.local(Page(shelf.title, "", null, listOf(shelf.copy(title = "", kind = if (shelf.items.all { it.isSong }) ShelfKind.LIST else ShelfKind.GRID))))) } }
}

private fun navIcon(type: String?) = when {
    type == null -> Ic.Note
    "RELEASE" in type -> Ic.Note
    "TREND" in type || "CHART" in type -> Ic.Trend
    else -> Ic.Explore
}

/** The end of a page that goes on: scrolling here loads the next part. */
@Composable
private fun LoadMore(next: Next, load: suspend () -> Unit) {
    var failed by remember(next) { mutableStateOf(false) }
    Box(Modifier.fillMaxWidth().padding(16.dp).heightIn(min = 48.dp), Alignment.Center) {
        if (failed) TextButton({ failed = false }) { Text("Couldn't load more. Try again", color = Paper, fontWeight = FontWeight.Bold) }
        else {
            LaunchedEffect(next) { try { load() } catch (e: kotlinx.coroutines.CancellationException) { throw e } catch (e: Exception) { failed = true } }
            CircularProgressIndicator(Modifier.size(28.dp), color = Dim, strokeWidth = 2.dp)
        }
    }
}

/** A YouTube Music page as shelves: carousels of covers, quick-pick song grids, tracklists, and grids. */
@Composable
fun PageContent(source: Page, actions: Actions, showHeader: Boolean, more: suspend () -> Unit, top: LazyListScope.() -> Unit = {}) {
    // an album's tracks come without art: they share the album cover
    val page = remember(source) {
        source.copy(shelves = source.shelves.map { sh -> sh.copy(items = sh.items.map {
            if (!it.isSong) it
            else it.copy(thumb = it.thumb ?: source.thumb, subtitle = it.subtitle.ifBlank { source.byline })
        }) })
    }
    val pageSongs = page.shelves.filter { it.kind == ShelfKind.LIST }.flatMap { s -> s.items.filter { it.isSong } }.map { it.toSong() }
    val columns = (LocalConfiguration.current.screenWidthDp / 200).coerceAtLeast(2)
    LazyColumn(Modifier.fillMaxSize(), state = source.scroll.value, contentPadding = PaddingValues(bottom = 24.dp)) {
        top()
        if (showHeader) item { if (page.artist) ArtistHeader(page, pageSongs, actions) else PageHeader(page, pageSongs, actions) }
        page.shelves.forEachIndexed { s, shelf ->
            if (shelf.title.isNotBlank()) item { SectionTitle(shelf.title, first = s == 0 && !showHeader, moreOf(shelf, actions)) }
            when {
                // genres and moods: even columns of tiles
                shelf.items.all { it.color != null } -> items(shelf.items.chunked(columns)) { row ->
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { MoodButton(it, Modifier.weight(1f)) { onItem(it, shelf.items, actions) } }
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
                // Explore's New releases / Charts / Moods buttons come with no artwork: rows with an icon, as Apple Music's Browse
                shelf.items.all { it.thumb == null && it.videoId == null } -> items(shelf.items) { item ->
                    Shortcut(navIcon(item.icon), item.title) { onItem(item, shelf.items, actions) }
                }
                shelf.kind == ShelfKind.CAROUSEL && shelf.items.all { it.isSong } && shelf.items.firstOrNull()?.round == false && shelf.items.size > 4 ->
                    item { QuickPicks(shelf.items, actions) }
                // shelves of covers scroll sideways
                shelf.kind == ShelfKind.CAROUSEL -> item {
                    LazyRow(contentPadding = PaddingValues(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        items(shelf.items) { item -> Card(item, Modifier.width(160.dp)) { onItem(item, shelf.items, actions) } }
                    }
                }
                shelf.kind == ShelfKind.GRID -> items(shelf.items.chunked(columns)) { row ->
                    Row(Modifier.padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        row.forEach { Card(it, Modifier.weight(1f)) { onItem(it, shelf.items, actions) } }
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
                else -> itemsIndexed(shelf.items) { i, item ->
                    // a list of songs is a tracklist, so it's numbered like one
                    if (item.isSong) SongRow(item.toSong(), number = i + 1) { onItem(item, shelf.items, actions) }
                    else EntityRow(item) { onItem(item, shelf.items, actions) }
                }
            }
        }
        page.next?.let { item { LoadMore(it, more) } }
    }
}

/** A song plays with the songs around it as the queue; anything else opens its page. */
private fun onItem(item: Item, around: List<Item>, actions: Actions) {
    val target = item.target
    if (target != null) return actions.open(target)
    val songs = around.filter { it.isSong }
    actions.play(songs.map { it.toSong() }, songs.indexOf(item).coerceAtLeast(0))
}

/** An album or playlist, as Apple Music shows one: the cover centred and large, its name under it, then Play and Shuffle. */
@Composable
private fun PageHeader(page: Page, songs: List<Song>, actions: Actions) {
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally) {
        if (page.thumb != null) Art(page.thumb, Modifier.widthIn(max = 360.dp).fillMaxWidth(0.66f).aspectRatio(1f).shadow(12.dp, RoundedCornerShape(10.dp)), 10)
        Text(page.title, Modifier.padding(top = 16.dp), style = Display.copy(fontSize = 22.sp, lineHeight = 26.sp), maxLines = 2, overflow = TextOverflow.Ellipsis, textAlign = TextAlign.Center)
        if (page.subtitle.isNotBlank()) Text(page.subtitle, Modifier.padding(top = 4.dp), color = Dim, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall, textAlign = TextAlign.Center)
        PlayShuffle(songs, actions)
    }
}

/** An artist: their photo full width, the name set over its lower edge. */
@Composable
private fun ArtistHeader(page: Page, songs: List<Song>, actions: Actions) {
    val screen = LocalConfiguration.current
    Column {
        Box(Modifier.fillMaxWidth().height(minOf(screen.screenWidthDp / 1.15f, screen.screenHeightDp * 0.6f).dp), Alignment.BottomStart) {
            AsyncImage(page.thumb, null, Modifier.fillMaxSize(), contentScale = androidx.compose.ui.layout.ContentScale.Crop)
            Box(Modifier.fillMaxSize().background(androidx.compose.ui.graphics.Brush.verticalGradient(0.55f to Color.Transparent, 1f to Bg)))
            Text(page.title, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), style = Masthead, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (page.subtitle.isNotBlank()) Text(page.subtitle, Modifier.padding(horizontal = 16.dp), color = Dim, maxLines = 2, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.bodySmall)
        Box(Modifier.padding(horizontal = 16.dp)) { PlayShuffle(songs, actions) }
    }
}

@Composable
private fun PlayShuffle(songs: List<Song>, actions: Actions) {
    if (songs.isEmpty()) return
    Row(Modifier.fillMaxWidth().padding(top = 16.dp), horizontalArrangement = Arrangement.spacedBy(12.dp)) {
        listOf(Triple(Ic.Play, "Play") { actions.play(songs, 0) }, Triple(Ic.Shuffle, "Shuffle") { actions.play(songs.shuffled(), 0) }).forEach { (icon, label, go) ->
            Row(Modifier.weight(1f).height(44.dp).clip(RoundedCornerShape(10.dp)).background(Panel).clickable(onClick = go), Arrangement.Center, Alignment.CenterVertically) {
                Ico(icon, null, Modifier.size(18.dp), tint = Paper); Spacer(Modifier.width(8.dp)); Text(label, color = Paper, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}

val SquareIsh = androidx.compose.foundation.shape.RoundedCornerShape(4.dp)

/** Songs YouTube picks for you: four rows that scroll sideways together. */
@Composable
private fun QuickPicks(items: List<Item>, actions: Actions) {
    // a row grows with the phone's text size
    val row = with(LocalDensity.current) { 24.sp.toDp() + 16.sp.toDp() + 12.dp }.coerceAtLeast(64.dp)
    LazyHorizontalGrid(GridCells.Fixed(4), Modifier.height(row * 4), contentPadding = PaddingValues(horizontal = 8.dp)) {
        itemsIndexed(items) { i, item ->
            val current = item.toSong().url == LocalNowId.current
            var menu by remember { mutableStateOf(false) }
            SongMenu(item.toSong(), menu) { menu = false }
            Row(Modifier.width(296.dp).combinedClickable(onLongClick = { menu = true }) { actions.play(items.map { it.toSong() }, i) }.padding(horizontal = 8.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                Art(item.thumb, Modifier.size(48.dp), 6)
                Column(Modifier.padding(start = 12.dp)) {
                    Text(item.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = if (current) FontWeight.ExtraBold else FontWeight.Medium, color = Paper)
                    Text(item.toSong().artist, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
                }
            }
        }
    }
}

@Composable
fun Card(item: Item, modifier: Modifier, onClick: () -> Unit) {
    var menu by remember { mutableStateOf(false) }
    val current = item.isSong && item.toSong().url == LocalNowId.current
    Column(modifier.combinedClickable(onLongClick = { if (item.isSong) menu = true }, onClick = onClick)) {
        if (item.isSong) SongMenu(item.toSong(), menu) { menu = false }
        // records are square; only people (artists) are round
        Box(contentAlignment = Alignment.BottomStart) {
            Art(item.thumb, Modifier.fillMaxWidth().aspectRatio(1f), if (item.round) 200 else 8)
            if (current) Box(Modifier.padding(8.dp).background(Bg, RoundedCornerShape(2.dp)).padding(6.dp)) { EqBars(LocalPlaying.current) }
        }
        Text(item.title, Modifier.fillMaxWidth().padding(top = 8.dp), maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = if (current) FontWeight.ExtraBold else FontWeight.Medium, color = Paper, style = MaterialTheme.typography.bodyMedium)
        if (item.subtitle.isNotBlank()) Text(item.subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
    }
}

@Composable
private fun EntityRow(item: Item, onClick: () -> Unit) {
    Row(Modifier.fillMaxWidth().clickable(onClick = onClick).padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        Art(item.thumb, Modifier.size(52.dp), if (item.round) 26 else 2)
        Column(Modifier.weight(1f).padding(horizontal = 14.dp)) {
            Text(item.title, maxLines = 1, overflow = TextOverflow.Ellipsis, fontWeight = FontWeight.Medium, color = Paper)
            if (item.subtitle.isNotBlank()) Text(item.subtitle, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Dim, style = MaterialTheme.typography.bodySmall)
        }
        Ico(Ic.Right, null, Modifier.size(18.dp), tint = Dim)
    }
}

@Composable
private fun MoodButton(item: Item, modifier: Modifier, onClick: () -> Unit) {
    // outlined in black and white; the genre's own colour would be the only colour on the page
    Box(modifier.height(48.dp).clip(SquareIsh).border(1.dp, Rule, SquareIsh).clickable(onClick = onClick), Alignment.CenterStart) {
        Text(item.title, Modifier.padding(horizontal = 12.dp), maxLines = 1, overflow = TextOverflow.Ellipsis, color = Paper, fontWeight = FontWeight.Medium)
    }
}

/** The small masthead at the top of each tab: the wordmark or the tab's name, set in the serif. */
@Composable
private fun Masthead(title: String, trailing: @Composable () -> Unit = {}) {
    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 12.dp, top = 18.dp, bottom = 10.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.weight(1f), style = Masthead)
        trailing()
    }
}

@Composable
private fun Avatar(account: AccountInfo?, size: Int, onClick: () -> Unit) {
    Box(Modifier.size(size.dp).clip(CircleShape).background(Panel).clickable(onClick = onClick), Alignment.Center) {
        Ico(Ic.Account, "Account", Modifier.fillMaxSize(), tint = Dim)
        if (account?.photo != null) AsyncImage(account.photo, null, Modifier.fillMaxSize())
    }
}

@Composable
fun HomeScreen(actions: Actions, account: AccountInfo?, signedIn: Boolean, openAccount: () -> Unit) {
    val head = @Composable { Masthead("kasic") { SessionButton(); Avatar(account, 30, openAccount) } }
    PageLoader(Target("FEmusic_home"), head) { page, more ->
        PageContent(page, actions, showHeader = false, more) {
            item { head() }
            if (!signedIn) item {
                Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                    Text("Your own mixes need your YouTube account. Signed in, songs also get blocked less.", color = Dim, style = MaterialTheme.typography.bodyMedium)
                    TextButton(actions.signIn, contentPadding = PaddingValues(0.dp)) { Text("Sign in with Google", color = Paper, fontWeight = FontWeight.Bold, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline) }
                }
            }
        }
    }
}

@Composable
fun ExploreScreen(actions: Actions, signedIn: Boolean) {
    key(signedIn) {
        PageLoader(Target("FEmusic_explore"), { Masthead("Explore") }) { page, more ->
            PageContent(page, actions, showHeader = false, more) { item { Masthead("Explore") } }
        }
    }
}

class SearchState {
    var query by mutableStateOf("")
    var page by mutableStateOf<Page?>(null)
    var searching by mutableStateOf(false)
    var error by mutableStateOf<String?>(null)
    var searched by mutableStateOf("")
    var suggestions by mutableStateOf(emptyList<String>())
    /** index into [InnerTube.searchFilters]: All, Songs, Artists, Albums, Playlists */
    var filter by mutableIntStateOf(0)
    private val prefs get() = Solver.app.getSharedPreferences("search", android.content.Context.MODE_PRIVATE)
    var recent by mutableStateOf(emptyList<String>())
    fun loadRecent() { if (recent.isEmpty()) recent = prefs.getString("recent", "")!!.split("\n").filter { it.isNotBlank() } }
    fun addRecent(q: String) { recent = (listOf(q) + recent.filter { !it.equals(q, true) }).take(12); prefs.edit().putString("recent", recent.joinToString("\n")).apply() }
    fun clearRecent() { recent = emptyList(); prefs.edit().remove("recent").apply() }
}

private val filterNames = listOf("All", "Songs", "Artists", "Albums", "Playlists")

/** [scope] outlives this tab, so a search still finishes after leaving it. */
@Composable
fun SearchScreen(s: SearchState, actions: Actions, scope: kotlinx.coroutines.CoroutineScope) {
    val focus = LocalFocusManager.current
    val keyboard = LocalSoftwareKeyboardController.current
    fun search() {
        if (s.query.isBlank()) return
        focus.clearFocus()
        keyboard?.hide()
        s.searched = s.query
        s.addRecent(s.query.trim())
        val query = s.query
        val filter = s.filter
        scope.launch {
            s.searching = true
            s.error = null
            val result = runCatching { withContext(Dispatchers.IO) { InnerTube.search(query, InnerTube.searchFilters[filter]) } }
            if (query != s.searched || filter != s.filter) return@launch // a newer search took over
            result
                .onSuccess { s.page = it }
                .onFailure { s.error = "Search failed: ${it.message}" }
            s.searching = false
        }
    }
    // suggestions follow the typing, a quarter second after it pauses
    LaunchedEffect(s.query) {
        if (s.query.isBlank() || s.query == s.searched) { s.suggestions = emptyList(); return@LaunchedEffect }
        kotlinx.coroutines.delay(250)
        s.suggestions = withContext(Dispatchers.IO) { runCatching { InnerTube.suggestions(s.query) }.getOrDefault(emptyList()) }
    }
    Column(Modifier.fillMaxSize()) {
        Masthead("Search")
        // the query is written big, in the serif, on a single rule: the page's one focal point
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
            BasicTextField(
                s.query, { s.query = it }, Modifier.weight(1f),
                textStyle = Display, singleLine = true, cursorBrush = SolidColor(Paper),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
                keyboardActions = KeyboardActions(onSearch = { search() }),
                decorationBox = { field -> Box { if (s.query.isEmpty()) Text("Song or artist", style = Display.copy(color = Dim)); field() } },
            )
            if (s.query.isNotEmpty()) IconButton({ s.query = ""; s.page = null; s.searching = false; s.searched = ""; s.filter = 0 }) { Ico(Ic.Close, "Clear", Modifier.size(20.dp), tint = Dim) }
            else IconButton({ search() }) { Ico(Ic.Search, "Search", Modifier.size(22.dp), tint = Dim) }
        }
        HorizontalDivider(Modifier.padding(horizontal = 16.dp), 1.dp, Rule)
        LaunchedEffect(Unit) { s.loadRecent() }
        // filter chips, once there is something searched
        if (s.searched.isNotEmpty() && s.query == s.searched) LazyRow(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 10.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            itemsIndexed(filterNames) { i, name ->
                val on = s.filter == i
                Text(name, Modifier.clip(CircleShape).background(if (on) Paper else Panel).clickable { if (!on) { s.filter = i; search() } }.padding(horizontal = 14.dp, vertical = 7.dp),
                    color = if (on) Bg else Paper, fontWeight = FontWeight.Medium, style = MaterialTheme.typography.bodyMedium)
            }
        }
        s.error?.let { Text(it, Modifier.padding(16.dp), color = Paper, style = MaterialTheme.typography.bodySmall) }
        when {
            s.suggestions.isNotEmpty() && s.query != s.searched -> LazyColumn(Modifier.fillMaxSize()) {
                items(s.suggestions) { text ->
                    Row(Modifier.fillMaxWidth().clickable { s.query = text; search() }.padding(horizontal = 16.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Ico(Ic.Search, null, Modifier.size(18.dp), tint = Dim)
                        Text(text, Modifier.padding(start = 14.dp), color = Paper, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            s.searching -> Loading()
            s.page == null && s.recent.isNotEmpty() -> LazyColumn(Modifier.fillMaxSize()) {
                item {
                    Row(Modifier.fillMaxWidth().padding(start = 16.dp, end = 4.dp, top = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("Recent", Modifier.weight(1f), style = Heading)
                        TextButton(s::clearRecent) { Text("Clear", color = Dim) }
                    }
                }
                items(s.recent) { text ->
                    Row(Modifier.fillMaxWidth().clickable { s.query = text; search() }.padding(horizontal = 16.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Ico(Ic.History, null, Modifier.size(18.dp), tint = Dim)
                        Text(text, Modifier.padding(start = 14.dp), color = Paper, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            s.page == null -> Text("Type a name and press search on the keyboard.", Modifier.padding(16.dp), color = Dim)
            s.page!!.shelves.isEmpty() -> Text("Nothing found for \u201C${s.searched}\u201D.", Modifier.padding(16.dp), color = Dim)
            else -> key(s.page!!.scroll) {
                PageContent(s.page!!, actions, showHeader = false, more = {
                    s.page?.let { now ->
                        val longer = withContext(Dispatchers.IO) { InnerTube.more(now) }
                        if (s.page === now) s.page = longer // else there's a newer search
                    }
                })
            }
        }
    }
}

/** System / Light / Dark: three words, the chosen one in ink with an accent underline. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ThemePicker() {
    // with large text the choices go on a line of their own
    FlowRow(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 12.dp), Arrangement.SpaceBetween) {
        Text("Theme", Modifier.align(Alignment.CenterVertically), color = Dim)
        Row {
        ThemeSetting.names.forEachIndexed { i, name ->
            val on = ThemeSetting.mode == i
            Column(Modifier.selectable(on, role = androidx.compose.ui.semantics.Role.RadioButton) { ThemeSetting.set(i) }.padding(horizontal = 10.dp, vertical = 6.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(name, color = if (on) Paper else Dim, fontWeight = if (on) FontWeight.SemiBold else FontWeight.Normal)
                Box(Modifier.padding(top = 3.dp).width(18.dp).height(2.dp).background(if (on) Paper else Color.Transparent))
            }
        }
        }
    }
}

@Composable
fun LibraryScreen(actions: Actions, signedIn: Boolean, account: AccountInfo?, signOut: () -> Unit) {
    if (!signedIn) {
        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState())) {
            Masthead("Library")
            ThemePicker()
            HorizontalDivider(Modifier.padding(horizontal = 16.dp), 1.dp, Rule)
            Shortcut(Ic.Download, "Downloads") { actions.open(Target("local:downloads")) }
            Column(Modifier.padding(16.dp)) {
                Text("Your liked songs, playlists and history live in your YouTube account.", style = Heading)
                TextButton(actions.signIn, Modifier.padding(top = 12.dp), contentPadding = PaddingValues(0.dp)) { Text("Sign in with Google", color = Paper, fontWeight = FontWeight.Bold, textDecoration = androidx.compose.ui.text.style.TextDecoration.Underline) }
            }
        }
        return
    }
    val head = @Composable {
        Column {
            Masthead("Library") {
                var menu by remember { mutableStateOf(false) }
                Box {
                    Avatar(account, 30) { menu = true }
                    DropdownMenu(menu, { menu = false }, containerColor = Panel) {
                        account?.name?.let { Text(it, Modifier.padding(horizontal = 16.dp, vertical = 8.dp), color = Dim, style = MaterialTheme.typography.bodySmall) }
                        DropdownMenuItem({ Text("Sign out", color = Paper) }, { menu = false; signOut() }, leadingIcon = { Ico(Ic.SignOut, null, Modifier.size(18.dp), tint = Dim) })
                    }
                }
            }
            ThemePicker(); HorizontalDivider(Modifier.padding(horizontal = 16.dp), 1.dp, Rule)
            Shortcut(Ic.Heart, "Liked songs") { actions.open(Target("VLLM")) }
            Shortcut(Ic.History, "History") { actions.open(Target("FEmusic_history")) }
            Shortcut(Ic.Download, "Downloads") { actions.open(Target("local:downloads")) }
        }
    }
    PageLoader(Target("FEmusic_liked_playlists"), head) { page, more -> PageContent(page, actions, showHeader = false, more) { item { head() } } }
}

@Composable
private fun Shortcut(icon: Int, label: String, onClick: () -> Unit) {
    Column(Modifier.fillMaxWidth().clickable(onClick = onClick)) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 14.dp), verticalAlignment = Alignment.CenterVertically) {
            Ico(icon, null, Modifier.size(22.dp), tint = Paper)
            Text(label, Modifier.weight(1f).padding(start = 14.dp), fontSize = 18.sp, color = Paper)
            Ico(Ic.Right, null, Modifier.size(18.dp), tint = Dim)
        }
        HorizontalDivider(Modifier.padding(start = 52.dp), 1.dp, Rule)
    }
}

/** Songs saved on the phone, and the ones downloading now with their progress. Live: it updates as downloads move. */
@Composable
private fun DownloadsScreen(actions: Actions) {
    val saved = Downloads.songs()
    val active = Downloads.active.values.toList()
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Column(Modifier.padding(horizontal = 16.dp, vertical = 8.dp)) {
                Text("Downloads", style = Display)
                Text("${saved.size} " + (if (saved.size == 1) "song" else "songs") + " on this phone" + if (active.isNotEmpty()) ", ${active.size} downloading" else "", Modifier.padding(top = 4.dp), color = Dim, style = MaterialTheme.typography.bodySmall)
                PlayShuffle(saved, actions)
            }
        }
        if (active.isNotEmpty()) item { SectionTitle("Downloading", first = false, onMore = null) }
        items(active, key = { "a" + it.url }) { song ->
            val p = Downloads.progress[song.url]
            Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Art(song.thumb, Modifier.size(48.dp))
                Column(Modifier.weight(1f).padding(start = 12.dp)) {
                    Text(song.title, maxLines = 1, overflow = TextOverflow.Ellipsis, color = Paper, fontWeight = FontWeight.Medium)
                    Row(Modifier.padding(top = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                        val shown by androidx.compose.animation.core.animateFloatAsState(p ?: 0f, label = "dl")
                        Box(Modifier.weight(1f).height(3.dp).clip(CircleShape).background(Rule)) {
                            Box(Modifier.fillMaxWidth(shown).fillMaxHeight().background(Paper))
                        }
                        Text(if (p == null) "waiting" else "${(p * 100).toInt()}%", Modifier.padding(start = 10.dp).width(56.dp), style = Numeral, textAlign = TextAlign.End)
                    }
                }
            }
        }
        if (saved.isNotEmpty()) item { SectionTitle("On this phone", first = false, onMore = null) }
        itemsIndexed(saved, key = { _, it -> "s" + it.url }) { i, song -> SongRow(song, number = i + 1) { actions.play(saved, i) } }
        if (saved.isEmpty() && active.isEmpty()) item {
            Text("Nothing downloaded yet. Open a song's \u22EE menu and tap Download: it then plays with no connection.", Modifier.padding(16.dp), color = Dim)
        }
    }
}

@Composable
fun BrowseScreen(target: Target, actions: Actions, back: () -> Unit) {
    Column(Modifier.fillMaxSize()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton(back) { Ico(Ic.Back, "Back", tint = Paper) }
        }
        if (target.browseId == "local:downloads") DownloadsScreen(actions)
        else PageLoader(target) { page, more -> PageContent(page, actions, showHeader = page.title.isNotBlank(), more) }
    }
}

private const val LOGIN_URL = "https://accounts.google.com/ServiceLogin?ltmpl=music&service=youtube&passive=true&continue=https%3A%2F%2Fmusic.youtube.com%2F"

/** Google's own sign-in page; once it lands on YouTube Music, keep its cookies. */
@SuppressLint("SetJavaScriptEnabled")
@Composable
fun SignInScreen(onDone: (Boolean) -> Unit) {
    Column(Modifier.fillMaxSize().background(Bg).systemBarsPadding()) {
        Row(Modifier.fillMaxWidth().padding(4.dp), verticalAlignment = Alignment.CenterVertically) {
            IconButton({ onDone(false) }) { Ico(Ic.Close, "Cancel", tint = Paper) }
            Text("Sign in with Google", style = Heading.copy(fontSize = 18.sp))
        }
        AndroidView(
            factory = { ctx ->
                WebView(ctx).apply {
                    settings.javaScriptEnabled = true
                    settings.domStorageEnabled = true
                    // Google turns away sign-in from embedded browsers it recognises by the "wv" mark
                    settings.userAgentString = settings.userAgentString.replace("; wv", "")
                    CookieManager.getInstance().setAcceptThirdPartyCookies(this, true)
                    webViewClient = object : WebViewClient() {
                        override fun onPageFinished(view: WebView, url: String) {
                            if (!url.startsWith("https://music.youtube.com")) return
                            val cookies = CookieManager.getInstance().getCookie("https://music.youtube.com") ?: return
                            if (Account.signIn(cookies)) onDone(true)
                        }
                    }
                    // what an ended sign-in left behind would pass for a new one
                    CookieManager.getInstance().removeAllCookies { loadUrl(LOGIN_URL) }
                }
            },
            modifier = Modifier.fillMaxSize(),
            // left running, the page goes on renewing cookies, and the ones kept here go stale
            onRelease = { it.destroy() },
        )
    }
}
