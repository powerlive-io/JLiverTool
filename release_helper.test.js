const assert = require("node:assert/strict");
const { test } = require("node:test");
const { EventEmitter } = require("node:events");
const fs = require("node:fs");
const https = require("node:https");
const os = require("node:os");
const path = require("node:path");
const { PassThrough } = require("node:stream");
const { buildMirror } = require("./release_helper");

const api =
  "https://api.github.com/repos/powerlive-io/JLiverTool/releases?per_page=100";
const download = "https://example.test/app";
const dest = path.join("release", "v1", "app");

function release(tag = "v1", name = "app", size = 4) {
  return {
    tag_name: tag,
    name: `Release ${tag}`,
    published_at: "2024-01-01T00:00:00Z",
    body: "Notes",
    assets: [
      { name, size, browser_download_url: `https://example.test/${name}` },
    ],
  };
}

function setup(t, respond) {
  const cwd = process.cwd();
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "release-helper-"));
  process.chdir(dir);
  t.after(() => {
    process.chdir(cwd);
    fs.rmSync(dir, { recursive: true, force: true });
  });

  const requests = [];
  t.mock.method(https, "get", (url, options, callback) => {
    requests.push(url);
    assert.equal(options.headers["User-Agent"], "Node.js");
    const req = new EventEmitter();
    const { status = 200, headers = {}, body, error } = respond(url);
    queueMicrotask(() => {
      if (error) return req.emit("error", error);
      const res = Object.assign(new PassThrough(), {
        statusCode: status,
        headers,
      });
      callback(res);
      setImmediate(() => {
        if (typeof body === "function") body(res, req);
        else res.end(body);
      });
    });
    return req;
  });
  const logs = [];
  const errors = [];
  t.mock.method(console, "log", (line) => logs.push(line));
  t.mock.method(console, "error", (...args) => errors.push(args.join(" ")));
  return { requests, logs, errors };
}

test("follows GitHub next links and asset redirects before building the index", async (t) => {
  const next = `${api}&page=2`;
  const first = release("v2", "new");
  first.body = "Use <app> & more";
  first.assets.push({ name: "new.blockmap" });
  const replies = {
    [api]: {
      headers: { link: `<${next}>; rel="last", <${next}>; rel="next"` },
      body: JSON.stringify([first]),
    },
    [next]: {
      headers: { link: `<${api}>; rel="prev"` },
      body: JSON.stringify([release()]),
    },
    "https://example.test/new": { body: "abcd" },
    [download]: { status: 301, headers: { location: "/moved" } },
    "https://example.test/moved": {
      status: 302,
      headers: { location: "https://cdn.test/file" },
    },
    "https://cdn.test/file": { body: "data" },
  };
  const { requests, logs, errors } = setup(t, (url) => replies[url]);
  await buildMirror();
  assert.deepEqual(requests, Object.keys(replies));
  assert.deepEqual(errors, []);
  assert.equal(fs.readFileSync("release/v2/new", "utf8"), "abcd");
  assert.equal(fs.readFileSync(dest, "utf8"), "data");
  const html = fs.readFileSync("releases.html", "utf8");
  assert.match(html, /<h2>Release v2<\/h2>.*<h2>Release v1<\/h2>/);
  assert.ok(
    html.includes('<a href="https://raw.vjoi.cn/jlivertool/v1/app">app</a>'),
  );
  assert.ok(html.includes("<pre>Notes</pre>"));
  assert.ok(html.includes("<pre>Use &lt;app&gt; &amp; more</pre>"));
  assert.ok(!html.includes(".blockmap"));
  assert.equal(logs.at(-1), "All releases downloaded to ./release/<tagname>/");
});

test("a failed later page does not publish an incomplete index or start downloads", async (t) => {
  const { requests } = setup(t, (url) =>
    url === api
      ? {
          headers: { link: `<${api}&page=2>; rel="next"` },
          body: JSON.stringify([release()]),
        }
      : { status: 503 },
  );
  fs.writeFileSync("releases.html", "previous");
  await assert.rejects(buildMirror(), /HTTP 503/);
  assert.deepEqual(requests, [api, `${api}&page=2`]);
  assert.equal(fs.readFileSync("releases.html", "utf8"), "previous");
});

test("only publishes a size-checked replacement and skips it on the next run", async (t) => {
  let body = "bad";
  const { requests, logs, errors } = setup(t, (url) =>
    url === api ? { body: JSON.stringify([release()]) } : { body },
  );
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.writeFileSync(dest, "x");
  const renameSync = fs.renameSync;
  const rename = t.mock.method(fs, "renameSync", (temp, final) => {
    assert.equal(path.dirname(temp), path.dirname(dest));
    assert.equal(final, dest);
    assert.equal(fs.readFileSync(final, "utf8"), "x");
    assert.equal(fs.readFileSync(temp, "utf8"), "data");
    renameSync(temp, final);
  });
  await assert.rejects(buildMirror(), /asset download/);
  assert.match(errors[0], /expected 4 bytes, got 3/);
  assert.equal(rename.mock.callCount(), 0);
  assert.equal(fs.readFileSync(dest, "utf8"), "x");
  assert.deepEqual(fs.readdirSync(path.dirname(dest)), ["app"]);

  body = "data";
  await buildMirror();
  assert.equal(errors.length, 1);
  await buildMirror();
  assert.equal(rename.mock.callCount(), 1);
  assert.equal(fs.readFileSync(dest, "utf8"), "data");
  assert.deepEqual(requests, [api, download, api, download, api]);
  assert.ok(logs.includes("Skip (exists) v1/app"));
  assert.equal(errors.length, 1);
});

for (const [failure, reply] of Object.entries({
  "request error": { error: new Error("offline") },
  "request error after headers": {
    body: (res, req) => {
      res.write("da");
      req.emit("error", new Error("disconnected"));
    },
  },
  "HTTP error": { status: 404 },
  "response abort": {
    body: (res) => {
      res.write("da");
      res.emit("aborted");
    },
  },
  "response error": { body: (res) => res.destroy(new Error("reset")) },
  "premature close": { body: (res) => res.destroy() },
  "write error": { body: "data" },
  "rename error": { body: "data" },
})) {
  test(`${failure} leaves no partial file and the next run retries`, async (t) => {
    const releases = [release(), release("v0", "other")];
    let failed = false;
    const { requests, errors } = setup(t, (url) => {
      if (url === api) return { body: JSON.stringify(releases) };
      if (url === download && !failed) {
        failed = true;
        return reply;
      }
      return { body: "data" };
    });
    if (failure === "write error") {
      const create = fs.createWriteStream;
      t.mock.method(
        fs,
        "createWriteStream",
        (file, options) =>
          create(file, {
            ...options,
            fs: {
              open: fs.open,
              close: fs.close,
              write: (fd, buffer, offset, length, pos, cb) =>
                cb(new Error("disk full")),
            },
          }),
        { times: 1 },
      );
    }
    if (failure === "rename error") {
      t.mock.method(
        fs,
        "renameSync",
        () => {
          throw new Error("rename failed");
        },
        { times: 1 },
      );
    }
    await assert.rejects(buildMirror(), /asset download/);
    assert.ok(!fs.existsSync("releases.html"));
    assert.equal(errors.length, 1);
    assert.match(errors[0], /Download failed for v1:/);
    assert.deepEqual(fs.readdirSync(path.dirname(dest)), []);
    assert.equal(fs.readFileSync("release/v0/other", "utf8"), "data");

    await buildMirror();
    assert.equal(errors.length, 1);
    assert.deepEqual(requests, [
      api,
      download,
      "https://example.test/other",
      api,
      download,
    ]);
    assert.equal(fs.readFileSync(dest, "utf8"), "data");
    assert.deepEqual(fs.readdirSync(path.dirname(dest)), ["app"]);
  });
}
