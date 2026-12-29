import type { ResolveResult } from "./resolveBinary.js";

/** LanguageClient のうち、作り直しに必要な部分だけ（テストで差し替えるため）。 */
export interface RestartableClient {
  start(): Promise<void>;
  stop(): Promise<void>;
}

export type ResolveError = Extract<ResolveResult, { error: string }>["error"];

export type ReloadResult =
  | { path: string; started: Promise<void> }
  | { error: ResolveError };

interface Running {
  path: string;
  client: RestartableClient;
  started: Promise<void>;
}

/**
 * バイナリの再解決と LanguageClient の作り直しを担う（#1221）。
 *
 * `LanguageClient.restart()` は生成時の command を使い回すため、
 * `timelineDsl.serverPath` の変更を反映するには client を作り直す必要がある。
 */
export class ServerManager {
  private running: Running | undefined;

  constructor(
    private readonly resolve: () => ResolveResult,
    private readonly createClient: (binaryPath: string) => RestartableClient,
  ) {}

  /** 現在使うべきバイナリのパス。解決に失敗していれば undefined。 */
  get binaryPath(): string | undefined {
    return this.running?.path;
  }

  /**
   * 古い client を止め、再解決したパスで作り直す。
   * 解決に失敗した場合も古い client は止める（旧バイナリで動き続けさせない）。
   *
   * 同期的に切り替えるので、連続して呼んでも client は 1 つだけ残る。
   */
  reload(): ReloadResult {
    void this.dispose();

    const resolved = this.resolve();
    if ("error" in resolved) {
      return resolved;
    }

    const client = this.createClient(resolved.path);
    const started = client.start();
    // 呼び出し側が待たない場合に unhandled rejection にしない。
    started.catch(() => {});
    this.running = { path: resolved.path, client, started };
    return { path: resolved.path, started };
  }

  /** 現在の client を止める。 */
  async dispose(): Promise<void> {
    const old = this.running;
    this.running = undefined;
    if (!old) {
      return;
    }
    try {
      // 起動中の client は stop() できないので、起動の完了を待ってから止める。
      await old.started;
      await old.client.stop();
    } catch {
      // 起動に失敗した client には止める対象が無い。
      // 起動・停止の失敗は LanguageClient 自身が出力チャネルへ記録する。
    }
  }
}
