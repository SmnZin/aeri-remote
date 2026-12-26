const test = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");

function worker(fetch) {
  const listeners = {};
  const offline = { status: 200, offline: true };
  vm.runInNewContext(
    fs.readFileSync(path.join(__dirname, "../assets/sw.js"), "utf8"),
    {
      self: { addEventListener: (name, handler) => { listeners[name] = handler; } },
      fetch,
      caches: { match: async () => offline },
      Response,
    }
  );
  return {
    offline,
    async navigate() {
      let result;
      listeners.fetch({
        request: { mode: "navigate" },
        respondWith: (response) => { result = response; },
      });
      return result;
    },
  };
}

test("shows offline page when the server or proxy is unavailable", async () => {
  for (const fetch of [
    () => Promise.reject(new Error("network")),
    () => Promise.resolve({ status: 502 }),
    () => Promise.resolve({ status: 503 }),
    () => Promise.resolve({ status: 504 }),
  ]) {
    const sw = worker(fetch);
    assert.equal(await sw.navigate(), sw.offline);
  }
});

test("preserves normal responses and authentication errors", async () => {
  for (const status of [200, 401, 404]) {
    const response = { status };
    const sw = worker(() => Promise.resolve(response));
    assert.equal(await sw.navigate(), response);
  }
});
