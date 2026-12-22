import { afterEach, test } from "node:test";
import assert from "node:assert/strict";
import { clearMocks, mockIPC } from "@tauri-apps/api/mocks";
import { client } from "../src/ipc.ts";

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
