import * as cp from "child_process";
import * as vscode from "vscode";
import {
  LanguageClient,
  LanguageClientOptions,
  ServerOptions,
} from "vscode-languageclient/node";

let client: LanguageClient | undefined;

function getConfigString(key: string, fallback: string): string {
  return vscode.workspace.getConfiguration("rlang").get<string>(key) || fallback;
}

function commandExists(cmd: string): boolean {
  try {
    cp.execFileSync(process.platform === "win32" ? "where.exe" : "which", [cmd], { stdio: "ignore" });
    return true;
  } catch {
    return false;
  }
}

export async function activate(context: vscode.ExtensionContext): Promise<void> {
  if (!vscode.workspace.isTrusted) return;
  const compilerPath = getConfigString("compilerPath", "rlang");
  const lspPath = getConfigString("lspPath", "rlang-lsp");

  if (!commandExists(compilerPath)) {
    const choice = await vscode.window.showWarningMessage(
      `RLang compiler ('${compilerPath}') was not found on PATH. Install RLang or configure 'rlang.compilerPath'.`,
      "View Install Guide"
    );
    if (choice === "View Install Guide") {
      vscode.env.openExternal(vscode.Uri.parse("https://github.com/suryaprabhaz/RLang#quick-start"));
    }
  }

  if (commandExists(lspPath)) {
    const serverOptions: ServerOptions = {
      run: { command: lspPath },
      debug: { command: lspPath },
    };
    const clientOptions: LanguageClientOptions = {
      documentSelector: [{ scheme: "file", language: "rlang" }],
    };
    client = new LanguageClient("rlang-lsp", "RLang Language Server", serverOptions, clientOptions);
    await client.start();
  }

  context.subscriptions.push(
    vscode.commands.registerCommand("rlang.runFile", () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      const task = new vscode.Task({ type: "rlang" }, vscode.TaskScope.Workspace,
        "run", "RLang", new vscode.ProcessExecution(compilerPath, ["run", editor.document.fileName]));
      return vscode.tasks.executeTask(task);
    }),
    vscode.commands.registerCommand("rlang.buildFile", () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      const task = new vscode.Task({ type: "rlang" }, vscode.TaskScope.Workspace,
        "build", "RLang", new vscode.ProcessExecution(compilerPath, ["build", editor.document.fileName]));
      return vscode.tasks.executeTask(task);
    }),
    vscode.commands.registerCommand("rlang.checkFile", () => {
      const editor = vscode.window.activeTextEditor;
      if (!editor) return;
      const task = new vscode.Task({ type: "rlang" }, vscode.TaskScope.Workspace,
        "check", "RLang", new vscode.ProcessExecution(compilerPath, ["check", editor.document.fileName]));
      return vscode.tasks.executeTask(task);
    })
  );

  context.subscriptions.push(
    vscode.debug.registerDebugAdapterDescriptorFactory("rlang", {
      createDebugAdapterDescriptor(): vscode.ProviderResult<vscode.DebugAdapterDescriptor> {
        const debugPath = getConfigString("debugPath", "rlang-debug");
        return new vscode.DebugAdapterExecutable(debugPath, ["--dap"]);
      },
    })
  );
}

export async function deactivate(): Promise<void> {
  if (client) {
    await client.stop();
  }
}
