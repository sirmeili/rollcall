package io.github.sirmeili.rollcall

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.media.AudioManager
import android.media.ToneGenerator
import android.net.Uri
import android.os.Build
import android.os.VibrationEffect
import android.os.Vibrator
import android.os.VibratorManager
import android.provider.OpenableColumns
import android.util.Log
import android.webkit.CookieManager
import android.nfc.NfcAdapter
import android.nfc.Tag
import android.nfc.tech.MifareClassic
import androidx.activity.result.ActivityResult
import androidx.core.app.NotificationManagerCompat
import androidx.core.net.toUri
import com.getcapacitor.JSArray
import com.getcapacitor.JSObject
import com.getcapacitor.PermissionState
import com.getcapacitor.Plugin
import com.getcapacitor.PluginCall
import com.getcapacitor.PluginMethod
import com.getcapacitor.annotation.CapacitorPlugin
import com.getcapacitor.annotation.ActivityCallback
import com.getcapacitor.annotation.Permission
import com.getcapacitor.annotation.PermissionCallback
import io.github.sirmeili.rollcall.flavor.appFlavor
import io.github.sirmeili.rollcall.nfc.AndroidMifare
import io.github.sirmeili.rollcall.nfc.Hex
import io.github.sirmeili.rollcall.nfc.NfcState
import io.github.sirmeili.rollcall.nfc.TagReader
import io.github.sirmeili.rollcall.push.Notifier
import io.github.sirmeili.rollcall.push.PhoneNotification
import io.github.sirmeili.rollcall.push.PushBridge
import io.github.sirmeili.rollcall.share.SHARE_LOG_TAG
import io.github.sirmeili.rollcall.share.SharedFiles
import io.github.sirmeili.rollcall.storage.KeystoreKey
import io.github.sirmeili.rollcall.storage.PrefsValues
import io.github.sirmeili.rollcall.storage.SecureStore
import io.github.sirmeili.rollcall.upload.ModelUpload
import io.github.sirmeili.rollcall.upload.UPLOAD_LOG_TAG
import io.github.sirmeili.rollcall.upload.UploadCancelled
import java.io.File
import java.io.IOException
import java.io.InputStream
import java.util.concurrent.ConcurrentHashMap

/** Android 13's permission to show notifications, as the plugin names it to Capacitor. */
private const val NOTIFICATIONS = "notifications"

/**
 * The phone app's native side: NFC tag reads, QR scanning, encrypted storage, and phone
 * notifications (Android's permission to show them and tapped notifications here; the push
 * route, registering and the endpoint in [PushBridge]), shares from other apps (shared
 * files' copies in [SharedFiles]), and model files: picked in Android's document picker and
 * uploaded by streaming them ([ModelUpload]), never through the bridge.
 *
 * Derived keys stay in [TagReader]; only the UID, data blocks and `readOk` reach the web view.
 * Nothing here logs tag contents, the salt or stored values.
 */
@CapacitorPlugin(
    name = "RollCall",
    permissions = [Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = NOTIFICATIONS)],
)
class RollCallPlugin : Plugin() {
    private val store by lazy { SecureStore(KeystoreKey::get, PrefsValues(context)) }
    private val push by lazy { PushBridge(context) }
    private val sharedFiles by lazy { SharedFiles(File(context.cacheDir, "shared")) }
    private var pending: PluginCall? = null

    /** Model uploads under way, by the web app's id for each. */
    private val uploads = ConcurrentHashMap<String, ModelUpload>()

    /** The documents picked with [pickModel], with their sizes: the only content addresses
     * [uploadModel] reads. */
    private val picked = ConcurrentHashMap<String, Long>()
    private var salt: ByteArray? = null

    private companion object {
        const val TONE_VOLUME = 80
        const val TONE_MS = 150
        val READ_OK_BUZZ = longArrayOf(0, 80)
        val READ_FAILED_BUZZ = longArrayOf(0, 60, 80, 60)
        const val COUNT_BUFFER_BYTES = 64 * 1024
    }

    @PluginMethod
    fun appInfo(call: PluginCall) {
        val info = context.packageManager.getPackageInfo(context.packageName, 0)
        call.resolve(JSObject().put("version", info.versionName ?: "unknown"))
    }

    @PluginMethod
    fun nfcStatus(call: PluginCall) {
        call.resolve(JSObject().put("status", status()))
    }

    private fun status(): String {
        val adapter = NfcAdapter.getDefaultAdapter(context)
        val mifare = context.packageManager.hasSystemFeature(NfcState.MIFARE_FEATURE)
        return NfcState.of(adapter != null, mifare, adapter?.isEnabled == true)
    }

    /** Wait for the next tag. Only one read waits at a time; a newer one replaces it. */
    @PluginMethod(returnType = PluginMethod.RETURN_PROMISE)
    fun readTag(call: PluginCall) {
        val saltBytes =
            runCatching { Hex.decode(call.getString("salt").orEmpty()) }.getOrNull()
                ?.takeIf { it.isNotEmpty() }
                ?: return call.reject("salt must be hex")
        if (NfcAdapter.getDefaultAdapter(context) == null) return call.reject("no NFC")
        synchronized(this) {
            pending?.reject("replaced by a newer read")
            call.setKeepAlive(true)
            pending = call
            salt = saltBytes
        }
        activity.runOnUiThread { startReader(activity) }
    }

    @PluginMethod
    fun cancelRead(call: PluginCall) {
        take()?.reject("cancelled")
        call.resolve()
    }

    /**
     * Reader mode stays on while the app is in front, and tags that arrive while no read is
     * waiting are ignored. Android reports a tag once when it comes near, so a spool left on
     * the phone is not read again; it has to be lifted and tapped. Reader mode also keeps
     * Android's own tag handling away, and its "tag found" sound is off: that sound plays
     * before the read is done, so the app beeps only once the whole tag has been read.
     */
    private fun startReader(activity: Activity) {
        NfcAdapter.getDefaultAdapter(activity)?.enableReaderMode(
            activity,
            ::onTag,
            NfcAdapter.FLAG_READER_NFC_A or
                NfcAdapter.FLAG_READER_SKIP_NDEF_CHECK or
                NfcAdapter.FLAG_READER_NO_PLATFORM_SOUNDS,
            null,
        )
    }

    private fun onTag(tag: Tag) {
        val key = synchronized(this) { salt } ?: return
        val result =
            runCatching {
                val mifare = MifareClassic.get(tag) ?: error("not a MIFARE Classic tag")
                TagReader.read(AndroidMifare(mifare), key)
            }
        // A failed read (tag pulled away, wrong tag) rejects; the Scan page asks again.
        val call = take() ?: return
        result.fold(
            onSuccess = { read ->
                beep(ToneGenerator.TONE_PROP_ACK)
                call.resolve(
                    JSObject()
                        .put("tagUid", read.tagUid)
                        .put("blocks", JSArray(read.blocks))
                        .put("readOk", read.readOk),
                )
            },
            onFailure = {
                beep(ToneGenerator.TONE_PROP_NACK)
                call.reject("tag read failed")
            },
        )
    }

    private var tones: ToneGenerator? = null

    /**
     * Say a read is done: a beep at the notification volume, and a vibration so it is felt
     * even with the sound off. A failed read gets another tone and two short buzzes.
     */
    private fun beep(tone: Int) {
        runCatching {
            val generator = tones ?: ToneGenerator(AudioManager.STREAM_NOTIFICATION, TONE_VOLUME).also { tones = it }
            generator.startTone(tone, TONE_MS)
        }
        runCatching { buzz(if (tone == ToneGenerator.TONE_PROP_ACK) READ_OK_BUZZ else READ_FAILED_BUZZ) }
    }

    private fun buzz(pattern: LongArray) {
        val vibrator =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                context.getSystemService(VibratorManager::class.java)?.defaultVibrator
            } else {
                @Suppress("DEPRECATION")
                context.getSystemService(Vibrator::class.java)
            } ?: return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            vibrator.vibrate(VibrationEffect.createWaveform(pattern, -1))
        } else {
            @Suppress("DEPRECATION")
            vibrator.vibrate(pattern, -1)
        }
    }

    /** Take the waiting call, if any. Reader mode stays on. */
    private fun take(): PluginCall? {
        val call =
            synchronized(this) {
                val current = pending
                pending = null
                salt = null
                current
            }
        call?.setKeepAlive(false)
        return call
    }

    override fun handleOnResume() {
        super.handleOnResume()
        startReader(activity)
    }

    override fun handleOnPause() {
        NfcAdapter.getDefaultAdapter(activity)?.disableReaderMode(activity)
        super.handleOnPause()
    }

    override fun handleOnDestroy() {
        tones?.release()
        tones = null
        push.listen(null)
        super.handleOnDestroy()
    }

    override fun load() {
        super.load()
        push.listen { endpoint -> notifyListeners("pushEndpoint", endpoint) }
        // Shared files' copies left over from before, as when the app closed with one held.
        runCatching { sharedFiles.clear() }
        opened(activity?.intent)
        shared(activity?.intent)
    }

    override fun handleOnNewIntent(intent: Intent) {
        super.handleOnNewIntent(intent)
        opened(intent)
        shared(intent)
    }

    /** Another app shared a file or text to RollCall: tell the web app, once, even if it
     * isn't listening yet. A file comes with any text shared alongside it; the web app
     * chooses between them and decides what it opens. */
    private fun shared(intent: Intent?) {
        if (intent == null || intent.action != Intent.ACTION_SEND) return
        val file = sharedUri(intent)
        val text = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
        intent.removeExtra(Intent.EXTRA_TEXT)
        if (file != null) {
            intent.removeExtra(Intent.EXTRA_STREAM)
            intent.clipData = null
            return sharedFile(file, text)
        }
        if (text == null) return
        notifyListeners("shared", JSObject().put("text", text), true)
    }

    /** A shared file's event: its fields, with the text shared alongside it, if any. */
    private fun sharedEvent(text: String?): JSObject = JSObject().apply { if (text != null) put("text", text) }

    /** The shared file's address: the stream, or the one item some apps send only as clip
     * data. */
    private fun sharedUri(intent: Intent): Uri? {
        val stream =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                intent.getParcelableExtra(Intent.EXTRA_STREAM, Uri::class.java)
            } else {
                @Suppress("DEPRECATION")
                intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
            }
        return stream ?: intent.clipData?.takeIf { it.itemCount == 1 }?.getItemAt(0)?.uri
    }

    /**
     * Copy a shared file into the app's cache, off the main thread (a model can be up to
     * 95 MB), then tell the web app its path, name and size, to upload it from
     * ([uploadModel]). The web app clears the copy once its upload succeeds or it lets go of
     * the file ([clearShared]). Only another app's content is taken.
     * A file refused, or one that can't be copied, is sent as `unreadable`, so the web app
     * can say so.
     */
    private fun sharedFile(uri: Uri, text: String?) {
        if (!SharedFiles.fromAnotherApp(uri.scheme, uri.authority, context.packageName)) {
            Log.w(SHARE_LOG_TAG, "Refused a shared file that isn't another app's content")
            notifyListeners("shared", sharedEvent(text).put("unreadable", true), true)
            return
        }
        val resolver = context.contentResolver
        Thread {
            val copy =
                runCatching {
                    sharedFiles.copy(resolver.openInputStream(uri) ?: error("no content"))
                }.onFailure {
                    Log.w(SHARE_LOG_TAG, "Couldn't copy a shared file: ${it.javaClass.simpleName}")
                }.getOrNull()
            val event =
                if (copy == null) {
                    sharedEvent(text).put("unreadable", true)
                } else {
                    sharedEvent(text)
                        .put("path", copy.absolutePath)
                        .put("name", SharedFiles.fileName(displayName(uri)))
                        .put("size", copy.length())
                }
            // Listeners are added on the plugins' thread; tell them there.
            bridge.execute { notifyListeners("shared", event, true) }
        }.start()
    }

    /** The name the sharing app gives the file, or the last part of its address. */
    private fun displayName(uri: Uri): String? =
        runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
                if (cursor.moveToFirst()) cursor.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment

    /** The web app is done with a shared file (uploaded, let go, or not taken): delete its
     * copy. */
    @PluginMethod
    fun clearShared(call: PluginCall) {
        val path = call.getString("path") ?: return call.reject("path required")
        runCatching { sharedFiles.remove(path) }
        call.resolve()
    }

    /** Choose a model file in Android's document picker. The web app gets its address, name
     * and size, never its bytes; an unanswered pick resolves with nothing. Any type is offered,
     * since 3MF and STL files rarely carry a type of their own; the web app checks the name. */
    @PluginMethod
    fun pickModel(call: PluginCall) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        startActivityForResult(call, intent, "modelPicked")
    }

    @ActivityCallback
    private fun modelPicked(call: PluginCall?, result: ActivityResult) {
        call ?: return
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null) return call.resolve(JSObject())
        // Counting a document's bytes, when its app gives no size, reads the whole file.
        Thread {
            val size = sizeOf(uri)
            if (size == null) {
                Log.w(UPLOAD_LOG_TAG, "Couldn't read a picked file")
                return@Thread call.resolve(JSObject())
            }
            picked[uri.toString()] = size
            call.resolve(
                JSObject()
                    .put("source", uri.toString())
                    .put("name", SharedFiles.fileName(displayName(uri)))
                    .put("size", size),
            )
        }.start()
    }

    /** A document's size: as its app gives it, else counted by reading it through; null when
     * it can't be read. */
    private fun sizeOf(uri: Uri): Long? {
        val given =
            runCatching {
                context.contentResolver.query(uri, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
                    if (cursor.moveToFirst() && !cursor.isNull(0)) cursor.getLong(0) else null
                }
            }.getOrNull()
        return given ?: runCatching { context.contentResolver.openInputStream(uri)?.use { count(it) } }.getOrNull()
    }

    private fun count(input: InputStream): Long {
        val buffer = ByteArray(COUNT_BUFFER_BYTES)
        var total = 0L
        while (true) {
            val read = input.read(buffer)
            if (read < 0) return total
            total += read
        }
    }

    /**
     * Upload a model file to `url` (#493): a shared file's copy (its path) or a picked document
     * (its address), streamed off the plugins' thread with the web app's headers and the
     * session cookie, reporting `uploadProgress` events for its `id`. Resolves with the
     * server's status and body; rejects `cancelled` after [cancelUpload], or `dropped` when
     * the file can't be read, the connection fails or the upload stalls.
     */
    @PluginMethod
    fun uploadModel(call: PluginCall) {
        val id = call.getString("id") ?: return call.reject("id required")
        val url = call.getString("url") ?: return call.reject("url required")
        val source = call.getString("source")?.let(::uploadSource) ?: return call.reject("dropped", "dropped")
        val given = call.getObject("headers") ?: JSObject()
        val headers = given.keys().asSequence().associateWith { given.getString(it).orEmpty() }
        val cookie = runCatching { CookieManager.getInstance().getCookie(url) }.getOrNull()
        val upload =
            ModelUpload(url, ModelUpload.headers(headers, cookie), source.first, source.second, { percent ->
                bridge.execute { notifyListeners("uploadProgress", JSObject().put("id", id).put("percent", percent)) }
            })
        uploads[id] = upload
        Thread {
            runCatching { upload.run() }
                .onSuccess { call.resolve(JSObject().put("status", it.status).put("body", it.body)) }
                .onFailure {
                    val why = if (it is UploadCancelled) "cancelled" else "dropped"
                    if (why == "dropped") Log.w(UPLOAD_LOG_TAG, "A model upload failed: ${it.javaClass.simpleName}")
                    call.reject(why, why)
                }
            uploads.remove(id)
        }.start()
    }

    /** What to upload from `source`, with its length: one of the shared files' copies, or a
     * document picked here; null for anything else. */
    private fun uploadSource(source: String): Pair<Long, () -> InputStream>? {
        if (source.startsWith("content:")) {
            val size = picked[source] ?: return null
            val uri = source.toUri()
            return size to { context.contentResolver.openInputStream(uri) ?: throw IOException("no content") }
        }
        val copy = sharedFiles.held(source) ?: return null
        return copy.length() to { copy.inputStream() }
    }

    /** Stop the upload with `id`, if it is still under way. */
    @PluginMethod
    fun cancelUpload(call: PluginCall) {
        call.getString("id")?.let { uploads[it]?.cancel() }
        call.resolve()
    }

    /** A tapped phone notification opened the app: tell the web app its page, once, even if
     * it isn't listening yet. */
    private fun opened(intent: Intent?) {
        val path = intent?.getStringExtra(Notifier.EXTRA_PATH) ?: return
        intent.removeExtra(Notifier.EXTRA_PATH)
        notifyListeners("notificationOpened", JSObject().put("path", PhoneNotification.safePath(path)), true)
    }

    @PluginMethod
    fun pushRoute(call: PluginCall) {
        call.resolve(push.route())
    }

    @PluginMethod
    fun pushRegister(call: PluginCall) {
        val vapidKey = call.getString("vapidKey")?.takeIf { it.isNotEmpty() } ?: return call.reject("vapidKey required")
        runCatching { push.register(vapidKey) }
            .onSuccess { call.resolve() }
            .onFailure { call.reject("push registration failed") }
    }

    @PluginMethod
    fun pushUnregister(call: PluginCall) {
        runCatching { push.unregister() }
        call.resolve()
    }

    @PluginMethod
    fun pushEndpoint(call: PluginCall) {
        call.resolve(push.endpoint())
    }

    /** Whether RollCall may show notifications: Android 13's permission granted, and
     * notifications not turned off for the app in Android's settings. */
    @PluginMethod
    fun notificationPermission(call: PluginCall) {
        call.resolve(permission())
    }

    /** Ask for Android 13's permission to show notifications. Earlier Android versions have
     * none to ask, and say only whether notifications are turned on. */
    @PluginMethod
    fun requestNotificationPermission(call: PluginCall) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || getPermissionState(NOTIFICATIONS) == PermissionState.GRANTED) {
            return call.resolve(permission())
        }
        requestPermissionForAlias(NOTIFICATIONS, call, "permissionAnswered")
    }

    @PermissionCallback
    private fun permissionAnswered(call: PluginCall) {
        call.resolve(permission())
    }

    private fun permission(): JSObject {
        val granted = NotificationManagerCompat.from(context).areNotificationsEnabled()
        return JSObject().put("permission", if (granted) "granted" else "denied")
    }

    /** The name people know the route by: the UnifiedPush distributor app's ("ntfy"), or
     * "Google" for Google's push service (FCM). */
    @PluginMethod
    fun pushRouteName(call: PluginCall) {
        call.resolve(push.routeName())
    }

    /**
     * Use the server's Firebase client settings (absent: none), before choosing a route. When
     * they differ from the ones Firebase is running with, the app restarts itself to use them.
     */
    @PluginMethod
    fun pushConfigure(call: PluginCall) {
        if (!push.configure(call.getObject("firebase"))) return call.resolve()
        call.resolve(JSObject().put("restarting", true))
        push.restart()
    }

    // Each flavor has its own scanner (Flavors in android/README.md): some answer the call
    // themselves, others start an activity whose result comes back to qrScanned.
    @PluginMethod
    fun scanQr(call: PluginCall) {
        val intent = appFlavor.qrScanner.start(activity, call) ?: return
        startActivityForResult(call, intent, "qrScanned")
    }

    @ActivityCallback
    private fun qrScanned(call: PluginCall?, result: ActivityResult) {
        call?.resolve(JSObject().put("value", appFlavor.qrScanner.result(result.resultCode, result.data)))
    }

    @PluginMethod
    fun secureGet(call: PluginCall) {
        val name = call.getString("key") ?: return call.reject("key required")
        call.resolve(JSObject().put("value", store.get(name)))
    }

    @PluginMethod
    fun secureSet(call: PluginCall) {
        val name = call.getString("key") ?: return call.reject("key required")
        val value = call.getString("value") ?: return call.reject("value required")
        // On disk before the web app hears it is saved (#484).
        try {
            store.set(name, value)
        } catch (_: IOException) {
            return call.reject("not saved")
        }
        call.resolve()
    }

    @PluginMethod
    fun secureRemove(call: PluginCall) {
        val name = call.getString("key") ?: return call.reject("key required")
        try {
            store.remove(name)
        } catch (_: IOException) {
            return call.reject("not removed")
        }
        call.resolve()
    }
}
