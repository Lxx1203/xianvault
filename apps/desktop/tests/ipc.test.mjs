import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { client, openQuick } from "../src/ipc.ts";
import { quickClient } from "../src/quick.ts";
import { touchIdFor, touchIdProbe } from "../src/touchId.ts";

globalThis.window = {};
afterEach(clearMocks);

test("锁定后丢弃迟到的搜索、详情、明文密码和动态验证码，也不再请求旧会话", async () => {
  const pending = Promise.withResolvers();
  let current = true;
  let requests = 0;
  mockIPC(() => {
    requests++;
    return pending.promise;
  });
  const call = client(3, () => current, () => assert.fail("旧请求不应锁定新会话"));
  const replies = [
    call("search", { query: "demo" }),
    call("detail", { id: "sample" }),
    call("reveal", { id: "sample" }),
    call("totp", { id: "sample" }),
  ];
  current = false;
  pending.resolve("late response");
  for (const reply of replies) await assert.rejects(reply, /已锁定/);
  await assert.rejects(call("copy", { id: "sample", field: "password" }), /会话已结束/);
  await assert.rejects(call("copy", { id: "sample", field: "totp" }), /会话已结束/);
  assert.equal(requests, 4);
});

test("只处理当前会话的空闲锁定，忽略之前的活动通知", async () => {
  const pending = Promise.withResolvers();
  let current = 4;
  const expired = [];
  mockIPC(() => pending.promise);
  const api = epoch => client(epoch, () => current === epoch, () => expired.push(epoch));
  const old = api(4)("activity", {});
  current = 5;
  const active = api(5)("activity", {});
  pending.reject("SESSION_EXPIRED");
  await assert.rejects(old);
  await assert.rejects(active);
  assert.deepEqual(expired, [5]);
});

test("复制密码和动态验证码只传条目标识和字段，前端不请求明文", async () => {
  const calls = [];
  mockIPC((cmd, payload) => {
    calls.push({ cmd, payload });
    return true;
  });
  const call = client(2, () => true, () => assert.fail());
  const fields = ["password", "totp"];
  for (const field of fields) await call("copy", { id: "demo", field });
  assert.deepEqual(calls, fields.map(field => ({
    cmd: "vault",
    payload: { session: 2, request: { action: "copy", id: "demo", field } },
  })));
});

const vaults = ["个人密码库.sqlite3", "恢复的密码库 1.sqlite3"];
const ready = { available: true, enabled: true };
const disabled = { available: true, enabled: false };

test("触控 ID 仅操作列表内选中的库，开启只传主密码，关闭不传密码", async () => {
  const requests = [];
  mockIPC((command, payload) => {
    requests.push([command, payload]);
    return payload.request.action === "touchIdStatus" ? ready : true;
  });
  const call = client(7, () => true, () => assert.fail());
  for (const name of [null, "", "其他.sqlite3", "../个人密码库.sqlite3", "/tmp/个人密码库.sqlite3"]) {
    assert.equal(touchIdFor(call, vaults, name, assert.fail), undefined);
  }
  const api = touchIdFor(call, vaults, vaults[1], assert.fail);
  assert.deepEqual(await api.status(), ready);
  assert.equal(await api.enable("test-only"), true);
  assert.equal(await api.disable(), true);
  assert.deepEqual(requests, [
    ["vault", { session: 7, request: { action: "touchIdStatus", name: vaults[1] } }],
    ["vault", { session: 7, request: { action: "enableTouchId", password: "test-only" } }],
    ["vault", { session: 7, request: { action: "disableTouchId" } }],
  ]);
});

test("普通锁定不弹验证，快捷解锁忽略过期探测，失焦返回也只自动验证一次", async () => {
  const states = [];
  let prompts = 0;
  const update = status => states.push(status);
  const unlock = () => { prompts++; };
  const read = async () => ready;
  await touchIdProbe(false).check(read, update, unlock);
  assert.equal(prompts, 0);

  const probe = touchIdProbe(true);
  const first = Promise.withResolvers();
  const stale = probe.check(() => first.promise, update, unlock);
  probe.invalidate(); // StrictMode 的首次清理
  await probe.check(read, update, unlock);
  first.resolve(disabled);
  await stale;
  await probe.check(read, update, unlock);
  assert.deepEqual(states, [ready, ready, ready]);
  assert.equal(prompts, 1);
});

test("切换密码库、输入主密码、Esc 或卸载后，迟到的状态不能触发系统验证", async () => {
  const replies = vaults.map(() => Promise.withResolvers());
  const states = [];
  const update = status => states.push(status);
  mockIPC((_, { request }) => replies[vaults.indexOf(request.name)].promise);
  const call = client(2, () => true, () => assert.fail());
  const [first, second] = vaults.map(name => touchIdFor(call, vaults, name, assert.fail));
  const probe = touchIdProbe(true);
  const old = probe.check(first.status, update, assert.fail);
  probe.skipAuto();
  const current = probe.check(second.status, update, assert.fail);
  replies[1].resolve(disabled);
  await current;
  replies[0].resolve(ready);
  await old;
  assert.deepEqual(states, [disabled]);

  const typing = touchIdProbe(true);
  const pending = typing.check(first.status, update, assert.fail);
  typing.skipAuto();
  await pending;
  assert.deepEqual(states, [disabled, ready]);
  const closing = touchIdProbe(true);
  const late = closing.check(first.status, assert.fail, assert.fail);
  closing.invalidate();
  await late;
});

test("触控 ID 暂时不可用时保留授权状态，允许关闭且不会自动请求指纹", async () => {
  const actions = [];
  let enabled = true;
  mockIPC((_, { request }) => {
    actions.push(request.action);
    if (request.action === "disableTouchId") {
      enabled = false;
      return true;
    }
    return { available: false, enabled };
  });
  const api = touchIdFor(client(5, () => true, assert.fail), vaults, vaults[0], assert.fail);
  const probe = touchIdProbe(true);
  const states = [];
  await probe.check(api.status, status => states.push(status), assert.fail);
  assert.equal(await api.disable(), true);
  await probe.check(api.status, status => states.push(status), assert.fail);
  assert.deepEqual(states, [{ available: false, enabled: true }, { available: false, enabled: false }]);
  assert.deepEqual(actions, ["touchIdStatus", "disableTouchId", "touchIdStatus"]);
});

test("指纹不可用、未开启或探测失败均不妨碍主密码解锁，重新聚焦也不会补弹", async () => {
  for (const status of [{ available: false, enabled: true }, disabled, undefined]) {
    const actions = [];
    mockIPC((_, { request }) => {
      actions.push(request.action);
      if (request.action === "unlock") return { entries: [] };
      if (!status) throw "native error";
      return status;
    });
    const call = client(5, () => true, () => assert.fail());
    const api = touchIdFor(call, vaults, vaults[0], assert.fail);
    const probe = touchIdProbe(true);
    await probe.check(api.status, value => assert.deepEqual(value, status), assert.fail);
    await probe.check(async () => ready, value => assert.deepEqual(value, ready), assert.fail);
    await call("unlock", { name: vaults[0], password: "test-only" });
    assert.deepEqual(actions, ["touchIdStatus", "unlock"]);
  }
});

test("触控 ID 取消后可手动重试，重复点击只验证一次，解锁后使用新会话打开快捷搜索", async () => {
  const calls = [];
  const success = Promise.withResolvers();
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === "open_quick") return;
    if (calls.length === 1) throw "已取消触控 ID 验证，可使用主密码";
    return success.promise;
  });
  const api = touchIdFor(client(4, () => true, assert.fail), vaults, vaults[1],
    opened => openQuick(opened.status.session, true));
  await assert.rejects(api.unlock(), /已取消/);
  const retry = api.unlock();
  const again = api.unlock();
  assert.equal(calls.length, 2);
  success.resolve({ status: { session: 5 }, entries: [] });
  await Promise.all([retry, again]);
  const unlock = ["vault", { session: 4, request: { action: "unlockTouchId", name: vaults[1] } }];
  assert.deepEqual(calls, [unlock, unlock, ["open_quick", { session: 5, hideMain: true }]]);
});

test("解锁或开启指纹时会话失效，丢弃系统验证结果且不打开快捷搜索", async () => {
  let current = true;
  const pending = Promise.withResolvers();
  mockIPC(() => pending.promise);
  const api = touchIdFor(client(6, () => current, assert.fail), vaults, vaults[0], assert.fail);
  const unlock = api.unlock();
  const enable = api.enable("test-only");
  current = false;
  pending.resolve({ status: { session: 7 }, entries: [] });
  await assert.rejects(unlock, /锁定/);
  await assert.rejects(enable, /锁定/);
});

test("快捷搜索忽略乱序响应，关闭后丢弃未完成的搜索", async () => {
  const pending = new Map();
  mockIPC((cmd, payload) => {
    if (cmd === "close_quick") return;
    assert.equal(cmd, "quick");
    assert.equal(payload.request.action, "search");
    const task = Promise.withResolvers();
    pending.set(payload.request.query, task);
    return task.promise;
  });
  const api = quickClient();
  const old = api.search("git");
  const current = api.search("github");
  const result = { theme: "dark", entries: [{ id: "one" }] };
  pending.get("github").resolve(result);
  assert.deepEqual(await current, result);
  pending.get("git").resolve({ entries: [{ id: "two" }] });
  assert.equal(await old, undefined);
  const late = api.search("test");
  await api.close();
  pending.get("test").resolve(result);
  assert.equal(await late, undefined);
});

test("快捷窗口只复制所选字段一次，写入成功后才关闭", async () => {
  for (const field of ["username", "password"]) {
    const calls = [];
    const pending = Promise.withResolvers();
    mockIPC((cmd, payload) => {
      calls.push([cmd, payload]);
      return pending.promise;
    });
    const api = quickClient();
    const first = api.copy("second", field);
    await api.copy("second", field);
    assert.deepEqual(calls, [["quick", { request: { action: "copy", id: "second", field } }]]);
    pending.resolve(true);
    await first;
    assert.equal(calls[1][0], "close_quick");
    await api.copy("second", field);
    assert.equal(calls.length, 2);
  }
});

test("复制失败允许重试，会话失效立即关闭快捷窗口", async () => {
  const calls = [];
  mockIPC(cmd => {
    calls.push(cmd);
    if (cmd === "quick") throw calls.length === 1 ? "无法访问系统剪贴板" : "SESSION_EXPIRED";
  });
  const api = quickClient();
  await assert.rejects(api.copy("demo", "username"), /剪贴板/);
  assert.deepEqual(calls, ["quick"]);
  await assert.rejects(api.copy("demo", "password"), /已锁定/);
  await api.copy("demo", "password");
  assert.deepEqual(calls, ["quick", "quick", "close_quick"]);
});
