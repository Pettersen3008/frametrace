// SPDX-License-Identifier: MIT
//
// Checks how the settings page reads and writes the settings file. Run it with `node
// settings/test.js`. The layer reads the same file in `src/config.rs`, so a change to the format
// belongs in both places and in both tests.
"use strict";

const assert = require("node:assert");
const fs = require("node:fs");
const path = require("node:path");

const page = fs.readFileSync(path.join(__dirname, "index.html"), "utf8");
const script = page.slice(page.indexOf("<script>") + "<script>".length, page.indexOf("</script>"));
const { parse, serialize } = new Function(`${script}; return { parse, serialize };`)();

const file = `# A comment.
[overlay]
preset   = "compact"
position = "bottom-right"   # away from the boost meter
metrics  = ["fps", "lows", "gpu", "warp-drive"]

[limiter]
fps = 480

[game.252950.limiter]
fps = 240
`;

// Given a settings file, when read, then the general settings and the game's own are kept apart.
const state = parse(file);
assert.strictEqual(state.global.preset, "compact");
assert.strictEqual(state.global.position, "bottom-right");
assert.deepStrictEqual(state.global.metrics, ["fps", "lows", "gpu"]);
assert.strictEqual(state.global.fps, 480);
assert.strictEqual(state.global.opacity, 0.86, "a key the file leaves out keeps its default");
assert.deepStrictEqual(state.games, { 252950: { fps: 240 } });

// Given settings, when written and read again, then nothing changes.
assert.deepStrictEqual(parse(serialize(state)), state);

// Given values that make no sense, when read, then the defaults stay.
const nonsense = "[overlay]\nopacity = lots\npreset = huge\nmetrics = all\n[game.a.b.c]\nfps = 3\n[limiter]\nfps = -1\n";
assert.deepStrictEqual(parse(nonsense), parse(""));

console.log("settings page: ok");
