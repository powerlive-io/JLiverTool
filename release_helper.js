// get release list from github api
// and then write it as a simple html file
// auto download all release assets to ./release/tagname/
// https://api.github.com/repos/powerlive-io/JLiverTool/releases

const https = require("https");
const fs = require("fs");
const path = require("path");
const { randomUUID } = require("node:crypto");
const { pipeline } = require("node:stream/promises");
const { json } = require("node:stream/consumers");

const RELEASE_DIR = "release";
const RELEASES_URL =
  "https://api.github.com/repos/powerlive-io/JLiverTool/releases?per_page=100";

function request(url) {
  return new Promise((resolve, reject) => {
    let response;
    https
      .get(url, { headers: { "User-Agent": "Node.js" } }, (res) => {
        response = res;
        res.once("aborted", () => {
          res.destroy(new Error(`Response aborted: ${url}`));
        });
        resolve(res);
      })
      .on("error", (err) => {
        // After headers, the stream consumer owns the result.
        if (response) response.destroy(err);
        else reject(err);
      });
  });
}

async function get(url) {
  for (let redirects = 0; ; redirects++) {
    const res = await request(url);
    if (res.statusCode === 200) return res;

    // Drain discarded bodies; their status already determines the outcome.
    res.on("error", () => {}).resume();
    if (
      ![301, 302, 303, 307, 308].includes(res.statusCode) ||
      !res.headers.location
    ) {
      throw new Error(`HTTP ${res.statusCode}: ${url}`);
    }
    if (redirects === 5) throw new Error(`Too many redirects: ${url}`);
    url = new URL(res.headers.location, url).href;
  }
}

async function listReleases() {
  const releases = [];
  let url = RELEASES_URL;
  while (url) {
    const res = await get(url);
    const page = await json(res);
    if (!Array.isArray(page)) throw new Error(`Invalid release list: ${url}`);
    for (const release of page) {
      release.assets = release.assets.filter(
        (a) => !a.name.endsWith(".blockmap"),
      );
      releases.push(release);
    }
    url = res.headers.link?.match(/<([^>]+)>;\s*rel="next"/)?.[1];
  }
  return releases;
}

async function downloadAsset(tag, asset) {
  const dir = path.join(RELEASE_DIR, tag);
  const dest = path.join(dir, asset.name);
  const existing = fs.statSync(dest, { throwIfNoEntry: false });
  if (existing?.isFile() && existing.size === asset.size) {
    console.log(`Skip (exists) ${tag}/${asset.name}`);
    return;
  }

  console.log(`Downloading ${tag}/${asset.name} ...`);
  fs.mkdirSync(dir, { recursive: true });
  const res = await get(asset.browser_download_url);
  // Keep the old file untouched until a complete replacement can be renamed.
  const temp = path.join(dir, `${randomUUID()}.part`);
  try {
    await pipeline(res, fs.createWriteStream(temp, { flags: "wx" }));
    const size = fs.statSync(temp).size;
    if (asset.size != null && size !== asset.size) {
      throw new Error(
        `${asset.name}: expected ${asset.size} bytes, got ${size}`,
      );
    }
    fs.renameSync(temp, dest);
  } catch (err) {
    fs.rmSync(temp, { force: true });
    throw err;
  }
}

async function downloadReleases(releases) {
  let failures = 0;
  for (const release of releases) {
    await Promise.all(
      release.assets.map(async (asset) => {
        try {
          await downloadAsset(release.tag_name, asset);
        } catch (err) {
          failures++;
          console.error(
            `Download failed for ${release.tag_name}:`,
            err.message,
          );
        }
      }),
    );
  }
  if (failures) throw new Error(`${failures} asset download(s) failed`);
  console.log("All releases downloaded to ./release/<tagname>/");
}

function htmlText(value) {
  return (value ?? "").replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
}

async function buildMirror() {
  const releases = await listReleases();
  await downloadReleases(releases);
  let html =
    '<html lang="zh-CN"><head><meta charset="UTF-8"><title>JLiverTool Releases</title></head><body>';
  html += "<h1>JLiverTool Releases</h1>";
  html +=
    '<p>如有问题请联系 <a href="https://space.bilibili.com/475210">Xinrea</a></p>';
  releases.forEach((release) => {
    html += `<h2>${htmlText(release.name)}</h2>`;
    const published_at = new Date(release.published_at);
    html += `<p>${published_at.toLocaleString("zh-CN", { timeZone: "Asia/Shanghai" })}</p>`;
    html += `<pre>${htmlText(release.body)}</pre>`;
    html += "<ul>";
    release.assets.forEach((asset) => {
      const tag = release.tag_name.split("/").map(encodeURIComponent).join("/");
      html += `<li><a href="https://raw.vjoi.cn/jlivertool/${tag}/${encodeURIComponent(asset.name)}">${htmlText(asset.name)}</a></li>`;
    });
    html += "</ul>";
  });
  html += "</body></html>";
  fs.writeFileSync("releases.html", html);
}

if (require.main === module) {
  buildMirror()
    .then(() => {
      require("node:child_process").execFileSync(
        "scp",
        ["releases.html", "jwebsite:/var/www/html/tools/index.html"],
        { stdio: "inherit" },
      );
    })
    .catch((err) => {
      console.error(err);
      process.exitCode = 1;
    });
}

module.exports = { buildMirror };
