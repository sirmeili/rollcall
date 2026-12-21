# The phone app streams model uploads itself

The phone app sends its requests through Capacitor's native HTTP (ADR-0010), which takes over the WebView's `XMLHttpRequest`. It passes a request's whole body across the bridge in memory, so an 80 MB model needs one allocation larger than the app's heap: the upload ran out of memory and never answered, and the model field stayed at 0% (#493). In the phone app, model uploads now go through the RollCall plugin instead. It streams the file with Android's `HttpURLConnection` in fixed-length streaming mode, from a shared file's copy in the app's cache or from a document picked in Android's document picker, sending the web app's headers and the session cookie from Android's `CookieManager`, and reports progress as plugin events. The web app passes only the file's path or content address, name and size across the bridge, never its bytes. Every other request still uses Capacitor's native HTTP, and the desktop browser keeps `<input type="file">` and `XMLHttpRequest`.

We weighed the WebView's own `XMLHttpRequest`, which streams a `File` and reports progress. The pages come from the app itself, so the upload would be cross-site: the session cookie is `SameSite=Strict` and the server has no CORS, and loosening either would break the plain-HTTP LAN servers ADR-0011 allows, where a cross-site cookie can't be `Secure`. Chunked uploads would need a new server API, and `largeHeap` only moves the limit.

## Consequences

- In the phone app, Choose file opens Android's document picker rather than `<input type="file">`, which gives native code no file to read.
- A shared model's copy stays in the cache until its upload succeeds or the form lets go of the file (removed, replaced, cancelled or the form left), so Try again still works. Leftover copies are cleared at app start.
- The native upload gives the web app the same results as `XMLHttpRequest`: the server's status and body, a dropped connection or a cancel. A 401 tells the web app's unauthorized listeners, as other requests do. Connect and read timeouts of 30 s, and a stall of 30 s with no bytes written, end a stuck upload as a dropped connection.
- Photo uploads still go through Capacitor's native HTTP: photos are small enough.
