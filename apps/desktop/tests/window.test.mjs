import assert from "node:assert/strict";
import { after, test } from "node:test";
import { fileURLToPath } from "node:url";
import { emit } from "@tauri-apps/api/event";
import { clearMocks, mockIPC, mockWindows } from "@tauri-apps/api/mocks";
import { Window } from "happy-dom";
import { act, createElement, StrictMode } from "react";
import { runnerImport } from "vite";

// 在独立的 Node 测试进程中挂载真实主窗口，只模拟原生命令和窗口事件。
const window = new Window();
const { document, FormData, HTMLElement } = window;
Object.assign(globalThis, { window, document, FormData, HTMLElement, isTauri: true, IS_REACT_ACT_ENVIRONMENT: true });
after(() => window.happyDOM.close());
const { createRoot } = await import("react-dom/client");
const { module: { App } } = await runnerImport("/src/App.tsx", {
  root: fileURLToPath(new URL("..", import.meta.url)),
  resolve: { alias: [{ find: /\.css$/, replacement: ".css?raw" }] },
});

const vaultName = "测试库.sqlite3";
const entries = ["personal", "work"].map(username => ({
  id: username, username, title: "示例", url: "https://example.test", category: "", tags: [], favorite: false,
}));
entries.push({ ...entries[0], id: "empty", username: "", url: "" });
const get = selector => document.querySelector(selector);
const button = text => [...document.querySelectorAll("button")].find(b =>
  (b.getAttribute("aria-label") || b.textContent.trim()) === text);
const click = element => act(async () => element.click());
const send = (name, value) => act(async () => emit(name, value));

async function mount(t, { available = false, enabled = false, pending } = {}) {
  const calls = [];
  const opened = [];
  let epoch = 0;
  function status() {
    return {
      session: ++epoch, vaultName, vaults: [vaultName],
      preferences: { theme: "light", idleMinutes: 5, clipboardSeconds: 30 },
    };
  }
  mockWindows("main");
  mockIPC((command, args) => {
    const action = command === "vault" ? args.request.action : command;
    calls.push(action);
    switch (action) {
      case "lock": return status();
      case "quick_shortcut": return null;
      case "open_quick": opened.push(args); return;
      case "touchIdStatus": return { available, enabled };
      case "disableTouchId": enabled = false; return true;
      case "detail": return { ...entries.find(item => item.id === args.request.id), notes: "测试备注" };
      case "unlock":
      case "unlockTouchId": {
        const result = { status: status(), entries };
        return pending ? pending.promise.then(() => result) : result;
      }
      default: assert.fail(action);
    }
  }, { shouldMockEvents: true });
  const root = createRoot(document.body);
  t.after(async () => {
    await act(async () => root.unmount());
    clearMocks();
  });
  await act(async () => root.render(createElement(StrictMode, null, createElement(App))));
  return { calls, opened };
}

async function unlock() {
  get("input[name=password]").value = "test-only password";
  await click(get("button[type=submit]"));
}

test("设置、新建、编辑和删除弹窗都响应锁定快捷键，仍保留表单的复制行为", async t => {
  const { calls } = await mount(t);
  for (const modifier of [{ metaKey: true }, { ctrlKey: true }]) {
    for (const label of ["设置", "新建", "编辑", "删除条目"]) {
      await unlock();
      await click(button(label));
      const target = get("dialog[open] input") ?? get("dialog[open] button");
      const key = value => new window.KeyboardEvent("keydown", { ...modifier, key: value, bubbles: true, cancelable: true });
      assert.equal(target.dispatchEvent(key("c")), true);
      await act(async () => assert.equal(target.dispatchEvent(key("l")), false));
      assert.equal(get("dialog"), null);
      assert.equal(get("h1").textContent, "密码库已锁定");
    }
  }
  assert.equal(calls.includes("copy"), false);
  assert.equal(calls.filter(action => action === "lock").length, 9);
});

test("同名同站点账号的删除确认显示所选用户名和网址，不显示备注", async t => {
  await mount(t);
  await unlock();
  for (const [index, entry] of entries.entries()) {
    await click(document.querySelectorAll('[role="option"]')[index]);
    await click(button("删除条目"));
    assert.deepEqual([...document.querySelectorAll("dialog dd")].map(el => el.textContent),
      [entry.title, entry.username || "未填写", entry.url || "未填写"]);
    assert.doesNotMatch(get("dialog").textContent, /测试备注/);
    await click(button("取消"));
  }
});

test("系统无法验证时不展示指纹解锁，已授权的库仍可在设置中撤销", async t => {
  const { calls } = await mount(t, { enabled: true });
  assert.equal(get('[aria-label="使用触控 ID 解锁"]'), null);
  await unlock();
  await click(button("设置"));
  await click(button("触控 ID"));
  const toggle = get('[role="switch"]');
  assert.equal(toggle.getAttribute("aria-checked"), "true");
  await click(toggle);
  await click(button("关闭触控 ID"));
  assert.equal(toggle.getAttribute("aria-checked"), "false");
  assert.equal(toggle.disabled, true);
  assert.match(get("dialog").textContent, /已关闭触控 ID/);
  assert.deepEqual(calls.filter(action => action.endsWith("TouchId")), ["disableTouchId"]);
});

test("快捷解锁页主动隐藏后还原普通解锁，重新唤起时可以按 Esc 返回托盘", async t => {
  const { opened } = await mount(t);
  await send("quick-unlock", true);
  assert.equal(get("h1").textContent, "解锁后打开快捷搜索");
  get("input[name=password]").value = "unfinished";
  await send("quick-cancel");
  assert.equal(get("h1").textContent, "密码库已锁定");
  assert.equal(get("input[name=password]").value, "");
  assert.deepEqual(opened, []);
  await send("quick-unlock", true);
  await act(async () => window.dispatchEvent(new window.KeyboardEvent("keydown", { key: "Escape" })));
  assert.deepEqual(opened, [{ session: null, hideMain: true }]);
});

for (const [method, hidden] of [["unlockTouchId", true], ["unlock", false]]) {
  test(`主动隐藏主窗口取消快捷解锁，忽略迟到的${method === "unlock" ? "主密码" : "指纹"}结果`, async t => {
    const pending = Promise.withResolvers();
    const { calls, opened } = await mount(t, { available: method === "unlockTouchId", enabled: true, pending });
    await send("quick-unlock", hidden);
    if (method === "unlock") await unlock();
    assert.equal(calls.at(-1), method);
    await send("quick-cancel");
    await act(async () => pending.resolve());
    assert.equal(get("h1").textContent, "密码库已锁定");
    assert.deepEqual(opened, []);
    await unlock();
    await click(button("编辑"));
    await send("quick-cancel");
    assert.ok(get("dialog[open]"));
    assert.deepEqual(opened, []);
  });
}

test("指纹框引起的失焦不会取消快捷搜索，重复唤起仍以第一次的托盘状态为准", async t => {
  const pending = Promise.withResolvers();
  const { calls, opened } = await mount(t, { available: true, enabled: true, pending });
  await send("quick-unlock", true);
  await act(async () => window.dispatchEvent(new window.Event("blur")));
  await send("quick-unlock", false);
  await act(async () => pending.resolve());
  assert.equal(calls.filter(action => action === "unlockTouchId").length, 1);
  assert.deepEqual(opened, [{ session: 2, hideMain: true }]);
});
