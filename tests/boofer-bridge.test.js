import test from "node:test";
import assert from "node:assert/strict";
import { EXISTING_TAURI_COMMANDS, createBooferBridge } from "../src/core/boofer-bridge.js";

test("production Tauri bridge never fabricates multi-AI chat responses before backend contract", () => {
  const invoked = [];
  const bridge = createBooferBridge({
    isTauri: true,
    call: async (cmd, args) => {
      invoked.push([cmd, args]);
      return null;
    },
    emit: async () => {},
    listen: async () => () => {},
    sandboxFixtures: {
      simulateMultiAiStream: () => {
        throw new Error("Sandbox simulation must never run in Tauri production!");
      },
    },
  });

  assert.equal(bridge.sandbox, false);
  assert.equal(bridge.capabilities.multiAiStreaming, false);
  assert.equal(bridge.capabilities.orchestraRuntime, false);

  const result = bridge.dispatchMultiAiPrompt({
    conversation: { id: "c1", participants: [{ providerId: "claude-code" }] },
    targets: ["claude-code"],
    prompt: "Hello",
  });
  assert.equal(result.supported, false);
  assert.match(result.reason, /docs\/boofer-next-contract\.md/);
  assert.equal(invoked.length, 0, "must not invent or invoke unknown Tauri commands");
});

test("bridge only permits verified existing Tauri commands", async () => {
  assert.equal(EXISTING_TAURI_COMMANDS.has("running_apps"), true);
  assert.equal(EXISTING_TAURI_COMMANDS.has("compress_with_claude"), true);
  assert.equal(EXISTING_TAURI_COMMANDS.has("fake_invented_command"), false);

  const calls = [];
  const bridge = createBooferBridge({
    isTauri: true,
    call: async (cmd) => {
      calls.push(cmd);
      if (cmd === "running_apps") return [{ name: "Claude Code", memoryMb: 200 }];
      return null;
    },
  });

  const apps = await bridge.getRunningApps();
  assert.equal(apps.length, 1);
  assert.deepEqual(calls, ["running_apps"]);
});

test("browser sandbox mode enables isolated preview simulation cleanly", () => {
  let called = false;
  const bridge = createBooferBridge({
    isTauri: false,
    call: async () => null,
    sandboxFixtures: {
      simulateMultiAiStream: () => {
        called = true;
        return { supported: true, sandbox: true, cancel() {} };
      },
    },
  });

  assert.equal(bridge.sandbox, true);
  const res = bridge.dispatchMultiAiPrompt({
    conversation: { id: "c1" },
    targets: ["claude-code"],
    prompt: "Test",
  });
  assert.equal(called, true);
  assert.equal(res.supported, true);
  assert.equal(res.sandbox, true);
});
