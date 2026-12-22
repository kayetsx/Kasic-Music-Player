package app.kasic.android

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.IOException
import java.net.UnknownHostException

class DownloadsTest {
    @Test fun onlyConnectionTroubleKeepsADownload() {
        assertTrue(Downloads.isOffline(IOException("wrapped", UnknownHostException("www.youtube.com"))))
        assertTrue(Downloads.isOffline(java.net.SocketTimeoutException()))
        assertFalse(Downloads.isOffline(IllegalStateException("This video is unavailable")))
        assertFalse(Downloads.isOffline(IOException("Response code: 403")))
    }
}
