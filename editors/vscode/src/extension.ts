import * as fs from "node:fs";
import * as vscode from "vscode";
import { PreviewController } from "./preview";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
  TransportKind,
} from "vscode-languageclient/node";
import { resolveTdslBinary } from "./resolveBinary.js";
import { ResolveError, ServerManager } from "./serverManager.js";

/** インストール手順を案内する URL */
const INSTALL_URL = "https://github.com/keroway/timeline-dsl#installation";

/** deactivate() で停止するために保持する */
let manager: ServerManager | undefined;

export function activate(context: vscode.ExtensionContext): void {
  // client を作り直すたびに増えないよう、watcher と出力チャネルは共有する。
  const fileEvents =
    vscode.workspace.createFileSystemWatcher("**/*.tdsl");
  const outputChannel = vscode.window.createOutputChannel(
    "Timeline DSL Language Server",
    { log: true },
  );
  context.subscriptions.push(fileEvents, outputChannel);

  const clientOptions: LanguageClientOptions = {
    documentSelector: [{ scheme: "file", language: "tdsl" }],
    synchronize: {
      // .tdsl ファイルの変更を LSP サーバに通知する
      fileEvents,
    },
    outputChannel,
  };

  const server = new ServerManager(
    () =>
      resolveTdslBinary(
        configuredPath(),
        process.env,
        (p) => fs.existsSync(p),
        process.platform,
      ),
    (binaryPath) => createClient(binaryPath, clientOptions),
  );
  manager = server;
  context.subscriptions.push({ dispose: () => void server.dispose() });

  // 解決に失敗してもコマンドは登録し、実行時に理由を出す（#1221）。
  registerCommands(context, server);

  const initial = server.reload();
  if ("error" in initial) {
    showResolveError(initial.error);
  }
}

function configuredPath(): string {
  return vscode.workspace
    .getConfiguration("timelineDsl")
    .get<string>("serverPath", "");
}

function createClient(
  binaryPath: string,
  clientOptions: LanguageClientOptions,
): LanguageClient {
  const executable = {
    command: binaryPath,
    args: ["lsp"],
    transport: TransportKind.stdio,
  };
  const serverOptions: ServerOptions = { run: executable, debug: executable };
  return new LanguageClient(
    "timelineDsl",
    "Timeline DSL Language Server",
    serverOptions,
    clientOptions,
  );
}

function showResolveError(error: ResolveError): void {
  const msg =
    error === "configMissing"
      ? `Timeline DSL: \`timelineDsl.serverPath\` に指定されたパス "${configuredPath()}" が見つかりません。`
      : "Timeline DSL: \`tdsl\` バイナリが PATH 上に見つかりません。";

  void vscode.window
    .showErrorMessage(
      `${msg} LSP とプレビューは使えません。\n` +
        `インストール手順: brew tap keroway/tap && brew install tdsl\n` +
        `設定を直すか、インストール後に Restart Language Server を実行してください。\n` +
        `詳細: ${INSTALL_URL}`,
      "インストール手順を開く",
    )
    .then((selection) => {
      if (selection === "インストール手順を開く") {
        void vscode.env.openExternal(vscode.Uri.parse(INSTALL_URL));
      }
    });
}

/**
 * コマンドと、設定変更・保存の監視を登録する（#754, #1221）。
 */
function registerCommands(
  context: vscode.ExtensionContext,
  server: ServerManager,
): void {
  const preview = new PreviewController(() => server.binaryPath);
  context.subscriptions.push({ dispose: () => preview.dispose() });

  context.subscriptions.push(
    vscode.commands.registerCommand("timelineDsl.openPreview", async () => {
      const editor = vscode.window.activeTextEditor;
      // 無音で何も起きないのは禁止（#754）。理由を出す。
      if (!editor || editor.document.languageId !== "tdsl") {
        void vscode.window.showErrorMessage(
          "Timeline DSL: プレビューは .tdsl ファイルを開いた状態で実行してください。",
        );
        return;
      }
      if (editor.document.isUntitled) {
        void vscode.window.showErrorMessage(
          "Timeline DSL: プレビューには保存済みのファイルが必要です（`tdsl render` がパスを受け取るため）。",
        );
        return;
      }
      if (server.binaryPath === undefined) {
        void vscode.window.showErrorMessage(
          "Timeline DSL: `tdsl` バイナリを解決できないためプレビューできません。`timelineDsl.serverPath` か PATH を確認して Restart Language Server を実行してください。",
        );
        return;
      }
      await preview.open(editor.document);
    }),
  );

  context.subscriptions.push(
    vscode.commands.registerCommand("timelineDsl.restartServer", async () => {
      const result = server.reload();
      void preview.refresh();
      if ("error" in result) {
        showResolveError(result.error);
        return;
      }
      try {
        await result.started;
      } catch (error) {
        void vscode.window.showErrorMessage(
          `Timeline DSL: Language Server を起動できませんでした（${result.path}）: ${String(error)}`,
        );
        return;
      }
      void vscode.window.showInformationMessage(
        "Timeline DSL: Language Server を再起動しました。",
      );
    }),
  );

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (!event.affectsConfiguration("timelineDsl.serverPath")) {
        return;
      }
      const result = server.reload();
      void preview.refresh();
      if ("error" in result) {
        showResolveError(result.error);
      }
    }),
  );

  // 保存時に再描画する。入力のたびではなく保存契機にするのは、
  // 子プロセスの起動回数を抑えるため（debounce も PreviewController 側にある）。
  context.subscriptions.push(
    vscode.workspace.onDidSaveTextDocument((doc) => {
      preview.scheduleRefresh(doc);
    }),
  );
}

export function deactivate(): Thenable<void> | undefined {
  return manager?.dispose();
}
