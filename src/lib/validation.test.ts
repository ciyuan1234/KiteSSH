import assert from "node:assert/strict";
import test from "node:test";
import {
  applyStickyCtrl,
  parseQuickConnect,
  resolveTouchKeyPayload,
  validateHostForm,
} from "./validation.ts";

test("validateHostForm catches missing SSH fields, port range, and malformed PEM", () => {
  const errs = validateHostForm({
    protocol: "ssh",
    name: "   ",
    hostname: "bad host name",
    port: "70000",
    username: "",
    authKind: "private_key",
    password: "",
    privateKeyPem: "not-a-valid-pem-block",
    isEditing: false,
  });
  assert.equal(errs.name, "required");
  assert.equal(errs.hostname, "invalid");
  assert.equal(errs.port, "range");
  assert.equal(errs.username, "required");
  assert.equal(errs.privateKeyPem, "format");
});

test("validateHostForm allows keeping existing credential blank on edit and accepts local shell", () => {
  const editOk = validateHostForm({
    protocol: "ssh",
    name: "prod-01",
    hostname: "10.0.1.5",
    port: "22",
    username: "ops",
    authKind: "password",
    password: "",
    privateKeyPem: "",
    isEditing: true,
  });
  assert.deepEqual(editOk, {});

  const localOk = validateHostForm({
    protocol: "local",
    name: "Local zsh",
    hostname: "",
    port: "0",
    username: "",
    authKind: "password",
    password: "",
    privateKeyPem: "",
    isEditing: false,
  });
  assert.deepEqual(localOk, {});
});

test("parseQuickConnect handles ssh CLI flags, user@host:port, and protocol URIs", () => {
  assert.deepEqual(parseQuickConnect("ssh ops@10.0.0.8 -p 2222"), {
    protocol: "ssh",
    name: "10.0.0.8",
    username: "ops",
    hostname: "10.0.0.8",
    port: 2222,
  });
  assert.deepEqual(parseQuickConnect("rdp://10.0.2.18"), {
    protocol: "rdp",
    name: "10.0.2.18",
    username: "Administrator",
    hostname: "10.0.2.18",
    port: 3389,
  });
  assert.equal(parseQuickConnect("ops@10.0.0.8:99999"), null);
  assert.equal(parseQuickConnect("just searching"), null);
});

test("touch keybar produces standard ANSI sequences and sticky Ctrl control codes", () => {
  assert.equal(resolveTouchKeyPayload("ESC"), "\x1b");
  assert.equal(resolveTouchKeyPayload("UP"), "\x1b[A");
  assert.equal(resolveTouchKeyPayload("CTRL_C"), "\x03");
  assert.equal(applyStickyCtrl("c"), "\x03");
  assert.equal(applyStickyCtrl("l"), "\x0c");
  assert.equal(applyStickyCtrl("1"), "1");
});
