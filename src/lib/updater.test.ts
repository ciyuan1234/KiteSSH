import assert from "node:assert/strict";
import test from "node:test";
import { buildReleaseTagUrl, isNewerVersion } from "./updater.ts";

test("isNewerVersion compares semantic versions accurately", () => {
  assert.equal(isNewerVersion("0.1.1", "0.1.0"), true);
  assert.equal(isNewerVersion("v0.2.0", "0.1.9"), true);
  assert.equal(isNewerVersion("1.0.0", "0.9.9"), true);
  assert.equal(isNewerVersion("0.1.0", "0.1.0"), false);
  assert.equal(isNewerVersion("v0.1.0", "0.1.1"), false);
  assert.equal(isNewerVersion("0.2.0", "0.2.0-rc.1"), true);
  assert.equal(isNewerVersion("0.2.0-rc.1", "0.2.0"), false);
  assert.equal(isNewerVersion("invalid", "0.1.0"), false);
});

test("buildReleaseTagUrl normalizes tag prefix cleanly", () => {
  assert.equal(
    buildReleaseTagUrl("0.1.1"),
    "https://github.com/ciyuan1234/KiteSSH/releases/tag/v0.1.1",
  );
  assert.equal(
    buildReleaseTagUrl("v0.2.0"),
    "https://github.com/ciyuan1234/KiteSSH/releases/tag/v0.2.0",
  );
});
