const CACHE = "aeri-remote-offline-v1";

self.addEventListener("install", (event) => {
  event.waitUntil(caches.open(CACHE).then((cache) => cache.add("/offline.html")));
});

self.addEventListener("activate", (event) => {
  event.waitUntil(caches.keys().then((keys) => Promise.all(
    keys.filter((key) => key.startsWith("aeri-remote-offline-") && key !== CACHE)
      .map((key) => caches.delete(key))
  )));
});

self.addEventListener("fetch", (event) => {
  if (event.request.mode !== "navigate") return;
  const offline = async () => {
    const cached = await caches.match("/offline.html");
    return cached || Response.error();
  };
  event.respondWith(fetch(event.request).then((response) =>
    [502, 503, 504].includes(response.status) ? offline() : response
  ).catch(offline));
});
