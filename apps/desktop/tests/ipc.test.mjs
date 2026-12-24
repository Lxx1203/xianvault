import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { client } from "../src/ipc.ts";
import { quickClient } from "../src/quick.ts";

globalThis.window = {};
afterEach(clearMocks);

test("锁定后丢弃迟到的搜索、详情和明文密码，也不再请求旧会话", async () => {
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
  ];
  current = false;
  pending.resolve("late response");
  for (const reply of replies) await assert.rejects(reply, /已锁定/);
  await assert.rejects(call("copy", { id: "sample", field: "password" }), /会话已结束/);
  assert.equal(requests, 3);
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

test("复制只传条目标识和字段，前端不请求明文", async () => {
  const calls = [];
  mockIPC((cmd, payload) => {
    calls.push({ cmd, payload });
    return true;
  });
  const call = client(2, () => true, () => assert.fail());
  await call("copy", { id: "demo", field: "password" });
  assert.deepEqual(calls, [{
    cmd: "vault",
    payload: { session: 2, request: { action: "copy", id: "demo", field: "password" } },
  }]);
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
