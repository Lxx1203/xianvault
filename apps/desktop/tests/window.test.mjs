import assert from "node:assert/strict";
import { after, test } from "node:test";
import { readFileSync } from "node:fs";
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
const cancel = selector => act(async () => {
  get(selector).dispatchEvent(new window.Event("cancel", { cancelable: true }));
});
const type = (selector, text) => act(async () => {
  const input = get(selector);
  // 通过原生 setter 模拟用户输入，交给 React 的 onChange 更新表单。
  Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, "value").set.call(input, text);
  input.dispatchEvent(new window.Event("input", { bubbles: true }));
});

const token = code => ({ code, period: 30, expiresAt: (Math.floor(Date.now() / 30_000) + 1) * 30 });

async function mount(t, {
  integrityWarning = null, damagedCount = 0, backupDue = false, lastBackup = null, snooze, confirmRecords,
  available = false, enabled = false, pending, totp, backup, verifyBackup, purge, vaults = [vaultName],
  preferences = { theme: "light", idleMinutes: 5, clipboardSeconds: 30 }, configure, startup, shown,
} = {}) {
  const calls = [];
  const opened = [];
  const saves = [];
  const copies = [];
  const rows = new Map(entries.map(entry => [entry.id, entry]));
  const trash = new Map();
  const list = () => ({ entries: [...rows.values()], trashCount: trash.size });
  const configured = new Set(totp ? ["personal"] : []);
  let epoch = 0;
  let activeVault = vaults[0];
  function status() {
    return {
      session: ++epoch, vaultName: activeVault, vaults,
      preferences: { ...preferences },
    };
  }
  mockWindows("main");
  mockIPC(async (command, args) => {
    const action = command === "vault" ? args.request.action : command;
    calls.push(action);
    switch (action) {
      case "lock": await startup?.promise; return status();
      case "plugin:window|show": shown?.(document.documentElement.dataset.theme); return;
      case "configure": {
        const next = { ...args.request.preferences };
        await configure?.(next);
        preferences = next;
        return true;
      }
      case "confirmRecords": await confirmRecords?.(); integrityWarning = null; return true;
      case "quick_shortcut": return null;
      case "open_quick": opened.push(args); return;
      case "touchIdStatus": return { available, enabled };
      case "disableTouchId": enabled = false; return true;
      case "backup": return backup();
      case "snoozeBackup": return snooze();
      case "verifyBackup": return verifyBackup();
      case "restore": return { status: status(), entries: [], trashCount: 0, lastBackup: null };
      case "trash": return [...trash.values()];
      case "delete":
      case "restoreEntry":
      case "purge": {
        const { id } = args.request;
        if (action === "purge") purge?.();
        const [from, to] = action === "delete" ? [rows, trash] : [trash, rows];
        assert.ok(from.has(id));
        if (action !== "purge") to.set(id, from.get(id));
        from.delete(id);
        return list();
      }
      case "detail": {
        const { id } = args.request;
        return { ...rows.get(id), notes: "测试备注", hasTotp: configured.has(id) };
      }
      case "save": {
        const { input } = args.request;
        saves.push(input);
        const { password, notes, totp: key, ...summary } = input;
        summary.id ??= "new";
        rows.set(summary.id, summary);
        if (key) configured.add(summary.id);
        if (key === "") configured.delete(summary.id);
        return { id: summary.id, entries: [...rows.values()] };
      }
      case "totp":
        if (!configured.has(args.request.id)) throw "未设置动态验证码";
        return totp ? totp() : token("001234");
      case "copy": copies.push(args.request); return true;
      case "unlock":
      case "unlockTouchId": {
        activeVault = args.request.name;
        const result = { status: status(), ...list(), lastBackup, integrityWarning, damagedCount, backupDue };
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
  return { calls, opened, saves, copies };
}

async function unlock() {
  get("input[name=password]").value = "test-only password";
  await click(get("button[type=submit]"));
}

test("主窗口在保存的深色主题生效后才首次显示，后台锁库不重新显示", async t => {
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url)));
  assert.equal(config.app.windows.find(w => w.label === "main").visible, false);
  const startup = Promise.withResolvers();
  const themes = [];
  document.documentElement.dataset.theme = "light";
  await mount(t, { startup, shown: theme => themes.push(theme),
    preferences: { theme: "dark", idleMinutes: 5, clipboardSeconds: 30 } });
  assert.deepEqual(themes, []);
  await act(async () => startup.resolve());
  assert.deepEqual(themes, ["dark"]);
  await unlock();
  await send("vault-locked", 2);
  assert.ok(button("解锁密码库"));
  assert.deepEqual(themes, ["dark"]);
});

test("系统锁定立即关掉已打开的编辑器并回到解锁页", async t => {
  const { opened } = await mount(t, { enabled: true, available: true });
  await unlock();
  await click(button("新建"));
  assert.ok(get(".we-editor"));
  await send("system-lock");
  assert.equal(get(".we-editor"), null);
  assert.ok(button("解锁密码库"));
  assert.deepEqual(opened, []);
});

test("睡眠时取消快捷解锁，迟到的指纹响应不能重新打开密码库", async t => {
  const pending = Promise.withResolvers();
  const { calls, opened } = await mount(t, { available: true, enabled: true, pending });
  await send("quick-unlock", true);
  assert.equal(calls.at(-1), "unlockTouchId");
  await send("system-lock");
  await act(async () => pending.resolve());
  assert.ok(button("解锁密码库"));
  assert.deepEqual(opened, [{ session: null, hideMain: true }]);
  assert.equal(calls.filter(action => action === "unlockTouchId").length, 1);
});

for (const integrityWarning of ["missing", "mismatch"]) {
  test(`完整性警告 ${integrityWarning} 保留可读条目，必须明确核对后才恢复写入`, async t => {
    let fail = true;
    const { calls } = await mount(t, { integrityWarning, confirmRecords: () => {
      if (fail) throw "密码库发生冲突，请重新打开";
    } });
    await unlock();
    assert.match(get('[role="alert"]').textContent, integrityWarning === "missing"
      ? /旧版密码库.*移除/ : /删除或替换为旧版本/);
    assert.match(get(".ws-detail").textContent, /personal/);
    for (const action of ["新建", "编辑", "删除条目", "快捷搜索"]) assert.ok(button(action).disabled);
    await click(button("已核对条目"));
    await click(button("取消"));
    assert.ok(!calls.includes("confirmRecords"));
    await click(button("已核对条目"));
    await click(button("信任当前条目并建立校验"));
    assert.match(get('[role="alert"]').textContent, /密码库发生冲突/);
    assert.ok(button("新建").disabled);
    fail = false;
    await click(button("信任当前条目并建立校验"));
    assert.equal(get(".integrity-notice"), null);
    assert.equal(button("新建").disabled, false);
    assert.equal(button("快捷搜索").disabled, false);
  });
}

test("部分记录损坏时只读打开其余条目，提示数量且不能忽略", async t => {
  const { calls, copies } = await mount(t, { integrityWarning: "damaged", damagedCount: 2 });
  await unlock();
  assert.match(get(".integrity-notice").textContent, /有 2 条记录无法读取.*恢复到新库/);
  assert.equal(get(".integrity-notice button"), null);
  assert.equal(get(".backup-reminder"), null);
  assert.match(get(".ws-detail").textContent, /personal/);
  for (const action of ["新建", "编辑", "删除条目", "添加收藏", "快捷搜索"]) assert.ok(button(action).disabled);
  await click(button("复制密码"));
  assert.equal(copies.length, 1);
  await click(button("设置"));
  await click(button("备份与恢复"));
  await click(button("导出加密备份"));
  assert.match(get("dialog [role=alert]").textContent, /不能导出不完整的备份/);
  assert.ok(!calls.includes("backup"));
  assert.ok(button("恢复到新库"));
});

test("备份提醒在取消或失败后保留，成功导出或推迟后隐藏", async t => {
  let result = () => false;
  let saved = true;
  const { calls } = await mount(t, {
    backupDue: true, lastBackup: 1_700_000_000, backup: () => result(), snooze: () => saved,
  });
  await unlock();
  const reminder = () => get(".backup-reminder");
  assert.match(reminder().textContent, /2023\/11\/1[45]/);
  assert.equal(button("新建").disabled, false);
  await click(button("立即备份"));
  assert.ok(reminder());
  result = () => { throw "无法读写备份"; };
  await click(button("立即备份"));
  assert.match(get(".backup-reminder [role=alert]").textContent, /无法读写备份/);
  result = () => ({ savedAt: 1_800_000_000, recorded: false });
  await click(button("立即备份"));
  assert.equal(reminder(), null);
  assert.match(get(".app-alert").textContent, /未能记录/);

  await click(button("锁定"));
  await unlock();
  await click(button("7 天后提醒"));
  assert.equal(calls.at(-1), "snoozeBackup");
  assert.equal(reminder(), null);
  assert.equal(get(".app-alert"), null);

  saved = false;
  await click(button("锁定"));
  await unlock();
  await click(button("7 天后提醒"));
  assert.equal(reminder(), null);
  assert.match(get(".app-alert").textContent, /重启应用后可能再次提醒/);
});

test("从设置导出备份同样会关闭提醒，从未备份时说明没有记录", async t => {
  await mount(t, { backupDue: true, backup: () => ({ savedAt: 1_800_000_000, recorded: true }) });
  await unlock();
  assert.match(get(".backup-reminder").textContent, /还没有这个密码库的备份记录/);
  await click(button("设置"));
  await click(button("备份与恢复"));
  await click(button("导出加密备份"));
  assert.equal(get(".backup-reminder"), null);
});

test("快捷解锁遇到完整性警告会停留在主窗口", async t => {
  const { opened } = await mount(t, { available: true, enabled: true, integrityWarning: "mismatch" });
  await send("quick-unlock", true);
  assert.deepEqual(opened, []);
  assert.match(get('[role="alert"]').textContent, /完整性校验失败/);
  await send("system-lock");
  assert.equal(get(".integrity-notice"), null);
  assert.ok(button("解锁密码库"));
});

test("浅色主题的星标和辅助文字达到对比度要求，深色主题保留原色", () => {
  const css = path => readFileSync(new URL(path, import.meta.url), "utf8");
  const ui = css("../../../packages/ui/src/styles.css");
  const workspace = css("../src/workspace.css");
  const editor = css("../src/WorkspaceEditor.css");
  const color = name => ui.match(new RegExp(`--${name}: #([0-9a-f]+);`))[1];
  const luminance = hex => {
    const full = hex.length === 3 ? [...hex].map(x => x + x).join("") : hex;
    const [r, g, b] = full.match(/../g).map(pair => {
      const v = parseInt(pair, 16) / 255;
      return v <= .04045 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4;
    });
    return .2126 * r + .7152 * g + .0722 * b;
  };
  for (const bg of ["bg", "surface", "accent-soft"]) {
    const contrast = name => (luminance(color(bg)) + .05) / (luminance(color(name)) + .05);
    assert.ok(contrast("favorite") >= 3);
    assert.ok(contrast("hint") >= 4.5);
  }
  assert.match(ui, /::placeholder \{ color: var\(--hint\); opacity: 1;/);
  assert.match(workspace, /aria-selected="true"\] \.ws-row-name > span.*color: var\(--hint\)/);
  assert.match(workspace, /\.ws-star \{ color: var\(--favorite\)/);
  assert.match(editor, /\.we-star.*svg \{\s*color: var\(--favorite\)/);
  assert.match(ui, /data-theme="dark"[^}]+--favorite: #f1ba44/);
  assert.match(editor, /data-theme="dark"[^}]+#d59a26/);
});

test("网页预览只记住主题，重新打开时不保留密码输入", async t => {
  globalThis.isTauri = false;
  const root = createRoot(document.body);
  t.after(async () => {
    await act(async () => root.unmount());
    window.localStorage.clear();
    globalThis.isTauri = true;
  });
  const render = key => act(async () => root.render(createElement(App, { key })));
  await render(1);
  await type("input[name=password]", "test-only password");
  await click(button("切换到深色主题"));
  assert.equal(window.localStorage.length, 1);
  assert.equal(window.localStorage.getItem(window.localStorage.key(0)), "dark");
  await render(2);
  assert.equal(document.documentElement.dataset.theme, "dark");
  assert.equal(get("input[name=password]").value, "");
  await click(button("切换到浅色主题"));
  assert.equal(document.documentElement.dataset.theme, "light");
});

test("解锁页、设置和侧栏同步并持久化主题，保留密码输入、当前条目和其他偏好", async t => {
  const changes = [];
  const light = { theme: "light", idleMinutes: 15, clipboardSeconds: 60 };
  const dark = { ...light, theme: "dark" };
  await mount(t, { preferences: light, configure: value => changes.push(value) });
  const checkSettings = theme => {
    assert.equal(document.documentElement.dataset.theme, theme);
    assert.equal(button("浅色").getAttribute("aria-pressed"), String(theme === "light"));
    assert.equal(button("深色").getAttribute("aria-pressed"), String(theme === "dark"));
  };

  await type("input[name=password]", "test-only password");
  await click(button("切换到深色主题"));
  assert.equal(get("input[name=password]").value, "test-only password");
  assert.equal(document.documentElement.dataset.theme, "dark");
  assert.ok(button("切换到浅色主题"));
  await click(button("解锁密码库"));

  await click(document.querySelectorAll('[role="option"]')[1]);
  await click(button("设置"));
  checkSettings("dark");
  await click(button("深色"));
  await click(button("浅色"));
  checkSettings("light");
  await click(button("关闭设置"));
  assert.match(get('[role="option"][aria-selected="true"]').textContent, /work/);

  assert.ok(button("切换到深色主题")?.closest("aside"));
  await click(button("切换到深色主题"));
  assert.ok(button("切换到浅色主题")?.closest("aside"));
  assert.match(get('[role="option"][aria-selected="true"]').textContent, /work/);
  await click(button("设置"));
  checkSettings("dark");
  await click(button("关闭设置"));

  await click(button("锁定"));
  assert.equal(document.documentElement.dataset.theme, "dark");
  assert.ok(button("切换到浅色主题"));
  await unlock();
  assert.equal(document.documentElement.dataset.theme, "dark");
  assert.ok(button("切换到浅色主题")?.closest("aside"));
  await click(button("切换到浅色主题"));
  assert.equal(document.documentElement.dataset.theme, "light");
  assert.deepEqual(changes, [dark, light, dark, light]);
});

for (const source of ["解锁页", "侧栏", "设置"]) {
  test(`${source}切换主题保存中不重复请求，失败保留原主题并提示，允许重试`, async t => {
    let pending = Promise.withResolvers();
    const { calls } = await mount(t, { configure: () => pending?.promise });
    if (source !== "解锁页") await unlock();
    if (source === "设置") await click(button("设置"));
    const toDark = () => button(source === "设置" ? "深色" : "切换到深色主题");
    const requests = () => calls.filter(action => action === "configure").length;

    assert.ok(toDark());
    await click(toDark());
    assert.equal(requests(), 1);
    assert.equal(document.documentElement.dataset.theme, "dark");
    if (source === "侧栏") {
      assert.equal(button("设置").disabled, true);
      assert.equal(button("锁定").disabled, false);
    }
    await click(toDark() ?? button("切换到浅色主题"));
    assert.equal(requests(), 1);
    await act(async () => pending.reject("主题保存失败"));
    assert.equal(document.documentElement.dataset.theme, "light");
    assert.match(get('[role="alert"]').textContent, /主题保存失败/);

    pending = null;
    await click(toDark());
    assert.equal(requests(), 2);
    assert.equal(document.documentElement.dataset.theme, "dark");
    assert.equal(get('[role="alert"]'), null);
  });
}

test("侧栏和设置不显示密码库文件名，切换密码库仍使用完整文件名", async t => {
  const restored = "恢复的密码库 1.sqlite3";
  await mount(t, { available: true, vaults: [vaultName, restored] });
  const select = get("select");
  assert.deepEqual([...select.options].map(option => option.textContent), ["测试库", "恢复的密码库 1"]);
  await act(async () => {
    select.value = restored;
    select.dispatchEvent(new window.Event("change", { bubbles: true }));
  });
  await unlock();
  assert.equal(get(".ws-brand").textContent, "XianVault");
  assert.equal(get(".ws-brand [title]"), null);
  await click(button("设置"));
  await click(button("触控 ID"));
  await click(get('[role="switch"]'));
  assert.doesNotMatch(get("dialog").textContent, /恢复的密码库|sqlite/i);
  await click(button("备份与恢复"));
  assert.doesNotMatch(get("dialog").textContent, /恢复的密码库|sqlite/i);
  await click(button("关闭设置"));
  await click(button("锁定"));
  assert.equal(get("select").value, restored);
});

test("新建条目可录入密钥，编辑与收藏保留设置，移除需保存且可撤销", async t => {
  const { saves, calls } = await mount(t);
  await unlock();
  assert.ok(!calls.includes("totp"));
  await click(button("新建"));
  await type("#we-title", "验证码测试");
  await type("#we-password", "test-only password");
  assert.equal(get("#we-totp").type, "password");
  await type("#we-totp", "JBSWY3DPEHPK3PXP");
  await click(button("保存"));
  assert.match(document.body.textContent, /001234/);
  await click(button("添加收藏"));
  await click(button("编辑"));
  assert.equal(get("#we-totp"), null);
  await click(button("移除动态验证码"));
  await click(button("撤销移除"));
  await click(button("保存"));
  await click(button("编辑"));
  await click(button("更换密钥"));
  assert.equal(get("#we-totp").value, "");
  const uri = "otpauth://totp/example?secret=GEZDGNBVGY3TQOJQ";
  await type("#we-totp", uri);
  await click(button("保存"));
  await click(button("编辑"));
  await click(button("移除动态验证码"));
  await click(button("保存"));
  assert.deepEqual(saves.map(input => input.totp), ["JBSWY3DPEHPK3PXP", null, null, uri, ""]);
  assert.ok(saves.every(input => !("hasTotp" in input)));
  assert.equal(button("复制动态验证码"), undefined);
  assert.doesNotMatch(document.body.textContent, /001234/);
});

test("动态验证码倒计时仅在到期时刷新，复制仅发送条目标识和字段", async t => {
  t.mock.timers.enable({ apis: ["Date", "setTimeout"], now: 28_000 });
  const next = Promise.withResolvers();
  const { calls, copies } = await mount(t, { totp: () => Date.now() < 30_000 ? token("001234") : next.promise });
  await unlock();
  const requests = () => calls.filter(action => action === "totp").length;
  const initial = requests();
  assert.match(document.body.textContent, /001234/);
  assert.equal(get('[role="timer"]').textContent, "2 秒");
  await click(button("复制动态验证码"));
  assert.deepEqual(copies, [{ action: "copy", id: "personal", field: "totp" }]);
  await act(async () => t.mock.timers.tick(1000));
  assert.equal(get('[role="timer"]').textContent, "1 秒");
  assert.equal(requests(), initial);
  await act(async () => t.mock.timers.tick(1000));
  assert.equal(requests(), initial + 1);
  assert.doesNotMatch(document.body.textContent, /001234/);
  await act(async () => next.resolve(token("00005678")));
  assert.match(document.body.textContent, /00005678/);
  assert.equal(get('[role="timer"]').textContent, "30 秒");
  assert.ok(!calls.includes("activity"));
  await act(async () => window.dispatchEvent(new window.Event("blur")));
  assert.doesNotMatch(document.body.textContent, /00005678/);
  await act(async () => window.dispatchEvent(new window.Event("focus")));
  assert.match(document.body.textContent, /00005678/);
  await click(button("锁定"));
  assert.doesNotMatch(document.body.textContent, /00005678/);
  assert.equal(get('[role="timer"]'), null);
});

test("连续收到过期验证码时停止自动重试，用户可重试", async t => {
  let expired = true;
  await mount(t, { totp: () => expired ? { code: "654321", period: 30, expiresAt: 0 } : token("123456") });
  await unlock();
  assert.doesNotMatch(document.body.textContent, /654321/);
  assert.match(get('[role="alert"]').textContent, /验证码获取失败/);
  expired = false;
  await click(button("重试"));
  assert.match(document.body.textContent, /123456/);
});

test("切换条目和锁定后均丢弃迟到的动态验证码", async t => {
  let pending = Promise.withResolvers();
  const { calls } = await mount(t, { totp: () => pending.promise });
  await unlock();
  assert.ok(calls.includes("totp"));
  await click(document.querySelectorAll('[role="option"]')[1]);
  await act(async () => pending.resolve(token("123456")));
  assert.doesNotMatch(document.body.textContent, /123456/);
  assert.equal(button("复制动态验证码"), undefined);
  pending = Promise.withResolvers();
  await click(document.querySelectorAll('[role="option"]')[0]);
  assert.equal(calls.at(-1), "totp");
  await click(button("锁定"));
  await act(async () => pending.resolve(token("654321")));
  assert.equal(get("h1").textContent, "密码库已锁定");
  assert.doesNotMatch(document.body.textContent, /654321/);
});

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

test("关闭、取消和 Esc 均保护未保存的修改，继续编辑保留表单，还原原值后直接退出", async t => {
  const { saves } = await mount(t);
  await unlock();
  await click(button("编辑"));
  await type("#we-title", "未保存");
  await click(button("关闭"));
  assert.equal(document.activeElement, button("继续编辑"));
  await cancel(".we-discard");
  assert.equal(get("#we-title").value, "未保存");
  await click(button("取消"));
  await click(button("继续编辑"));
  await cancel(".we-editor");
  await click(button("继续编辑"));
  await type("#we-title", "示例");
  await cancel(".we-editor");
  assert.equal(get("dialog"), null);
  await click(button("新建"));
  await type("#we-tags", "未提交的标签");
  await click(button("取消"));
  await click(button("放弃更改"));
  assert.equal(get("dialog"), null);
  assert.equal(saves.length, 0);
});

test("保护验证码密钥和移除操作，锁定直接关闭放弃确认", async t => {
  const { saves } = await mount(t, { totp: () => token("123456") });
  await unlock();
  await click(button("编辑"));
  await click(button("更换密钥"));
  await type("#we-totp", "JBSWY3DPEHPK3PXP");
  await click(button("取消"));
  await click(button("继续编辑"));
  assert.equal(get("#we-totp").value, "JBSWY3DPEHPK3PXP");
  await click(button("取消更换"));
  await click(button("移除动态验证码"));
  await cancel(".we-editor");
  await act(async () => button("继续编辑").dispatchEvent(
    new window.KeyboardEvent("keydown", { key: "l", ctrlKey: true, bubbles: true, cancelable: true })));
  assert.equal(get("dialog"), null);
  assert.equal(get("h1").textContent, "密码库已锁定");
  assert.equal(saves.length, 0);
});

test("连续按 Esc 不会误关编辑器或丢失已修改的收藏状态", async t => {
  const { saves } = await mount(t);
  await unlock();
  await click(button("编辑"));
  await click(button("收藏"));
  for (let i = 0; i < 3; i++) {
    const key = new window.KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
    await act(async () => (get(".we-discard button") ?? get("#we-title")).dispatchEvent(key));
    assert.ok(key.defaultPrevented);
    assert.ok(get(".we-editor[open]"));
    assert.equal(!!get(".we-discard[open]"), i !== 1);
  }
  await click(button("继续编辑"));
  await click(button("保存"));
  assert.equal(saves[0].favorite, true);
});

test("移入回收站、恢复和彻底删除分离，失败可重试，关闭后移除回收站列表", async t => {
  let failed = true;
  const { calls } = await mount(t, { purge: () => { if (failed) throw "删除失败，请重试"; } });
  await unlock();
  const count = () => button("回收站").querySelector("span").textContent;
  const move = async () => {
    await click(button("删除条目"));
    await click(button("移入回收站"));
    assert.equal(count(), "1");
    assert.equal(document.querySelectorAll('[role="option"]').length, 2);
    await click(button("回收站"));
  };
  assert.equal(count(), "0");
  assert.ok(!calls.includes("trash"));
  await move();
  assert.match(get(".ws-trash").textContent, /personal/);
  assert.doesNotMatch(get(".ws-trash").textContent, /测试备注/);
  await click(button("恢复"));
  assert.equal(count(), "0");
  assert.match(get(".ws-trash").textContent, /回收站为空/);
  await click(button("关闭回收站"));
  assert.equal(get(".ws-trash"), null);
  assert.equal(document.querySelectorAll('[role="option"]').length, 3);
  await move();
  await click(button("彻底删除"));
  assert.match(get(".ws-delete").textContent, /无法撤销/);
  await cancel(".ws-delete");
  assert.ok(!calls.includes("purge"));
  await click(button("彻底删除"));
  await click(button("确认彻底删除"));
  assert.match(get(".ws-delete [role=alert]").textContent, /删除失败/);
  assert.equal(count(), "1");
  failed = false;
  await click(button("确认彻底删除"));
  assert.equal(count(), "0");
  assert.equal(get(".ws-delete"), null);
  assert.equal(document.querySelectorAll('[role="option"]').length, 2);
  await send("vault-locked", 2);
  assert.equal(get("dialog"), null);
});

test("仅验证能从锁定页和设置页执行，取消或出错清除旧提示，只有显式恢复才打开新库", async t => {
  let verify = () => ({ entries: 3, trashed: 2 });
  const { calls } = await mount(t, { verifyBackup: () => verify() });
  const submit = async label => {
    await type("input[name=password]", "test-only password");
    await click(button(label));
  };
  await click(button("从加密备份恢复"));
  assert.equal(get('button[type="submit"]'), button("仅验证备份"));
  await submit("仅验证备份");
  assert.match(get('[role="status"]').textContent, /正常条目 3 条，回收站 2 条/);
  assert.equal(get("input[name=password]").value, "");
  assert.equal(get("h1").textContent, "验证或恢复备份");
  await click(button("返回解锁"));
  await unlock();
  await click(button("设置"));
  await click(button("备份与恢复"));
  await submit("仅验证备份");
  assert.match(get('dialog [role="status"]').textContent, /验证通过/);
  verify = () => false;
  await submit("仅验证备份");
  assert.equal(get('dialog [role="status"]'), null);
  verify = () => { throw "备份验证失败"; };
  await submit("仅验证备份");
  assert.match(get("dialog [role=alert]").textContent, /验证失败/);
  assert.ok(!calls.includes("restore"));
  await submit("恢复到新库");
  assert.equal(calls.filter(c => c === "restore").length, 1);
  assert.equal(get("dialog"), null);
  assert.equal(document.querySelectorAll('[role="option"]').length, 0);
});

test("成功导出更新上次备份时间，取消和失败保持原值，记录失败单独提示", async t => {
  const savedAt = 1_700_000_000;
  let result = () => ({ savedAt, recorded: true });
  await mount(t, { backup: () => result() });
  await unlock();
  await click(button("设置"));
  await click(button("备份与恢复"));
  const exportFile = () => click(button("导出加密备份"));
  const last = () => get(".backup-export span").textContent;
  assert.match(last(), /本机暂无备份记录/);
  await exportFile();
  const saved = last();
  assert.ok(saved.includes(new Date(savedAt * 1000).toLocaleString("zh-CN")));
  result = () => false;
  await exportFile();
  assert.equal(last(), saved);
  assert.equal(get("dialog [role=status]"), null);
  result = () => { throw "文件已存在"; };
  await exportFile();
  assert.equal(last(), saved);
  assert.match(get("dialog [role=alert]").textContent, /文件已存在/);
  result = () => ({ savedAt: savedAt + 90000, recorded: false });
  await exportFile();
  assert.match(get("dialog [role=status]").textContent, /已保存，但未能记录/);
});
