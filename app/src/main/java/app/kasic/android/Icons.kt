package app.kasic.android

import androidx.compose.material3.Icon
import androidx.compose.material3.LocalContentColor
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.unit.dp
import androidx.compose.foundation.layout.size

/** Kasic's icons: Phosphor (MIT), regular weight, fill weight for selected and playback controls. */
object Ic {
    val Home = R.drawable.ph_house
    val HomeFill = R.drawable.ph_house_fill
    val Explore = R.drawable.ph_compass
    val ExploreFill = R.drawable.ph_compass_fill
    val Search = R.drawable.ph_magnifying_glass
    val SearchFill = R.drawable.ph_magnifying_glass_fill
    val Library = R.drawable.ph_playlist
    val LibraryFill = R.drawable.ph_playlist_fill
    val Play = R.drawable.ph_play_fill
    val Pause = R.drawable.ph_pause_fill
    val Next = R.drawable.ph_skip_forward_fill
    val Prev = R.drawable.ph_skip_back_fill
    val Shuffle = R.drawable.ph_shuffle
    val Repeat = R.drawable.ph_repeat
    val RepeatOne = R.drawable.ph_repeat_once
    val Queue = R.drawable.ph_queue
    val Lyrics = R.drawable.ph_microphone_stage
    val Down = R.drawable.ph_caret_down
    val Right = R.drawable.ph_caret_right
    val Back = R.drawable.ph_arrow_left
    val Close = R.drawable.ph_x
    val Account = R.drawable.ph_user_circle
    val AccountFill = R.drawable.ph_user_circle_fill
    val Note = R.drawable.ph_music_note_simple
    val Wave = R.drawable.ph_waveform
    val Heart = R.drawable.ph_heart_fill
    val HeartLine = R.drawable.ph_heart
    val Moon = R.drawable.k_moon
    val Together = R.drawable.k_together
    val Download = R.drawable.k_download
    val Downloaded = R.drawable.k_downloaded
    val Trend = R.drawable.k_trend
    val History = R.drawable.ph_clock_counter_clockwise
    val SignOut = R.drawable.ph_sign_out
    val More = R.drawable.ph_dots_three_vertical
}

@Composable
fun Ico(icon: Int, label: String?, modifier: Modifier = Modifier.size(24.dp), tint: Color = LocalContentColor.current) =
    Icon(painterResource(icon), label, modifier, tint)
