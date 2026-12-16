// The game's service worker, only for notifications: Chrome on Android shows them no other way. It
// caches nothing (no fetch handler), so every load still comes from the server (see nginx.conf).
self.addEventListener("install", function () { self.skipWaiting(); });
self.addEventListener("activate", function (e) { e.waitUntil(self.clients.claim()); });
// a tapped notification: to the game's tab if one is open (it handles "room:CODE" and "chat:CODE"),
// otherwise open the game, into the invite's room
self.addEventListener("notificationclick", function (e) {
  e.notification.close();
  var open = (e.notification.data && e.notification.data.open) || "";
  e.waitUntil(self.clients.matchAll({ type: "window", includeUncontrolled: true }).then(function (cs) {
    for (var i = 0; i < cs.length; i++) {
      if ("focus" in cs[i]) {
        cs[i].postMessage({ open: open });
        return cs[i].focus();
      }
    }
    return self.clients.openWindow(open.indexOf("room:") === 0 ? "./?join=" + encodeURIComponent(open.slice(5)) : "./");
  }));
});
