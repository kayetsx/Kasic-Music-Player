package app.kasic.android

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.IBinder
import androidx.core.app.NotificationCompat

/**
 * Holds the player service (and the session in it) while in a session. Without this, Android stops the player
 * when the app is left with nothing playing, such as to send the invite link, and the session ends.
 */
class SessionService : Service() {
    private val hold = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {}
        override fun onServiceDisconnected(name: ComponentName?) {}
    }

    override fun onCreate() {
        super.onCreate()
        getSystemService(NotificationManager::class.java)
            .createNotificationChannel(NotificationChannel("session", "Listen together", NotificationManager.IMPORTANCE_LOW))
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        startForeground(77, NotificationCompat.Builder(this, "session").setSmallIcon(R.drawable.k_together)
            .setContentTitle("Listen together").setContentText("You're in a session. Tap to open Kasic.").setContentIntent(open).setOngoing(true).build())
        bindService(Intent(this, PlaybackService::class.java), hold, Context.BIND_AUTO_CREATE)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int) = START_NOT_STICKY // a session doesn't outlive the process
    override fun onBind(intent: Intent?): IBinder? = null
    override fun onDestroy() { unbindService(hold); super.onDestroy() }
}
