import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { resolveTdslBinary } from "./resolveBinary.js";
import { ServerManager } from "./serverManager.js";

/** 設定値を差し替えられる ServerManager と、生成された client の記録を返す。 */
function setup(startResult: () => Promise<void> = () => Promise.resolve()) {
  const config = { serverPath: "/old/tdsl" };
  const clients: { path: string; stopped: boolean }[] = [];
  const manager = new ServerManager(
    () =>
      resolveTdslBinary(
        config.serverPath,
        {},
        (p) => p === "/old/tdsl" || p === "/new/tdsl",
        "linux",
      ),
    (path) => {
      const record = { path, stopped: false };
      clients.push(record);
      return {
        start: startResult,
        stop: async () => {
          record.stopped = true;
        },
      };
    },
  );
  return { config, clients, manager };
}

/** 待たずに走らせた停止処理を完了させる。 */
const settle = () => new Promise((resolve) => setImmediate(resolve));

describe("ServerManager", () => {
  it("パス変更後は古い client を止め、新しいパスで作り直す", async () => {
    const { config, clients, manager } = setup();
    manager.reload();
    config.serverPath = "/new/tdsl";
    manager.reload();
    await settle();

    assert.deepEqual(clients, [
      { path: "/old/tdsl", stopped: true },
      { path: "/new/tdsl", stopped: false },
    ]);
    assert.equal(manager.binaryPath, "/new/tdsl");
  });

  it("解決に失敗したらエラーを返し、古い client も止める", async () => {
    const { config, clients, manager } = setup();
    manager.reload();
    config.serverPath = "/missing/tdsl";
    const result = manager.reload();
    await settle();

    assert.deepEqual(result, { error: "configMissing" });
    assert.deepEqual(clients, [{ path: "/old/tdsl", stopped: true }]);
    assert.equal(manager.binaryPath, undefined);
  });

  it("解決に失敗した状態から、設定を直すと client を作れる", () => {
    const { config, clients, manager } = setup();
    config.serverPath = "/missing/tdsl";
    manager.reload();
    config.serverPath = "/new/tdsl";
    manager.reload();

    assert.deepEqual(clients, [{ path: "/new/tdsl", stopped: false }]);
  });

  it("起動中の client は起動の完了を待ってから止める", async () => {
    let finishStart = () => {};
    const { clients, manager } = setup(
      () => new Promise<void>((resolve) => (finishStart = resolve)),
    );
    manager.reload();
    const disposed = manager.dispose();
    await settle();
    assert.equal(clients[0].stopped, false);

    finishStart();
    await disposed;
    assert.equal(clients[0].stopped, true);
  });

  it("起動に失敗した client があっても作り直せる", async () => {
    const { clients, manager } = setup(() =>
      Promise.reject(new Error("spawn failed")),
    );
    const first = manager.reload();
    assert.ok("started" in first);
    await assert.rejects(first.started, /spawn failed/);
    manager.reload();
    await manager.dispose();

    assert.equal(clients.length, 2);
  });
});
