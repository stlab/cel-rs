import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { runInNewContext } from 'node:vm';
import { pathToFileURL } from 'node:url';

/** Supplies an independently owned extension host with a controllable client startup. */
interface ExtensionOptions {
  readonly configuredPath?: string;
  readonly workspaceRoot?: string;
  readonly modules?: unknown;
  readonly environment?: unknown;
  readonly folderEnvironment?: unknown;
  readonly workspaceFolderCount?: number;
  readonly workspaceRoots?: readonly string[];
  readonly folderEnvironments?: Record<string, unknown>;
  readonly readSource?: (file: string) => Promise<Uint8Array>;
  readonly start?: () => Promise<void>;
  readonly stop?: () => Promise<void>;
}

/** Creates a caller-owned, one-shot gate for an explicitly controlled suspension. */
function createGate() {
  let open: (() => void) | undefined;
  const promise = new Promise<void>((resolve) => { open = resolve; });
  assert.ok(open);
  return { promise, open };
}

/**
 * Creates an isolated instance of the real compiled extension with host-only adapters.
 * Filesystem/path resolution and module snapshot loading use the production modules.
 * The caller owns subscriptions and must deactivate/dispose the instance.
 * Complexity: O(n) time and space in compiled extension source bytes.
 */
function createExtension(options: ExtensionOptions = {}) {
  const errors: string[] = [];
  const subscriptions: { dispose(): void }[] = [];
  const notifications: { method: string; settings: unknown }[] = [];
  const events: Record<string, ((value: any) => void) | undefined> = {};
  const state: {
    starts: number;
    stops: number;
    watchers: number;
    command?: string;
    initial?: unknown;
  } = { starts: 0, stops: 0, watchers: 0 };

  /** Creates a disposable representing one caller-owned editor registration. */
  const register = () => ({ dispose() {} });
  /** Resolves distinct effective folder choices, including explicit null overrides. */
  const effectiveEnvironment = (scope?: { fsPath: string }) => {
    if (scope && options.folderEnvironments && Object.hasOwn(options.folderEnvironments, scope.fsPath)) {
      return options.folderEnvironments[scope.fsPath];
    }
    return scope && options.folderEnvironment !== undefined ? options.folderEnvironment : options.environment;
  };
  const host = {
    workspace: {
      workspaceFolders: options.workspaceRoots?.map((fsPath) => ({ uri: { fsPath } })) ??
        (options.workspaceRoot === undefined ? undefined :
          Array.from({ length: options.workspaceFolderCount ?? 1 }, () => ({ uri: { fsPath: options.workspaceRoot } }))),
      /** Returns only explicitly configured settings, preserving the caller's fallback. */
      getConfiguration: (_section: string, scope?: { fsPath: string }) => ({
        get: (name: string, fallback?: unknown) =>
          name === 'serverPath' ? options.configuredPath ?? process.execPath :
            name === 'modules' ? options.modules ?? fallback :
            name === 'environment' ? effectiveEnvironment(scope) ?? fallback : fallback,
      }),
      fs: {
        /** Loads the selected source through the case's controlled editor IO boundary. */
        readFile: (uri: { fsPath: string }) => (options.readSource ?? readFile)(uri.fsPath),
      },
      /** Creates the watcher owned by the extension context. */
      createFileSystemWatcher: () => {
        state.watchers++;
        return {
          dispose() {},
          onDidCreate: (callback: (value: any) => void) => { events.create = callback; return register(); },
          onDidChange: (callback: (value: any) => void) => { events.change = callback; return register(); },
          onDidDelete: (callback: (value: any) => void) => { events.delete = callback; return register(); },
        };
      },
      onDidChangeConfiguration: (callback: (value: any) => void) => { events.configuration = callback; return register(); },
      onDidChangeWorkspaceFolders: register,
      onDidSaveTextDocument: (callback: (value: any) => void) => { events.save = callback; return register(); },
    },
    window: {
      /** Retains visible startup/transport diagnostics for the owning case. */
      showErrorMessage: async (message: string) => { errors.push(message); },
    },
    Uri: {
      /** Preserves the mapped file's lexical filesystem and URI identity. */
      file: (file: string) => ({ fsPath: file, toString: () => pathToFileURL(file).href }),
    },
  };

  /** Creates the client boundary without launching an external language-server process. */
  function createClient(
    _id: string,
    _name: string,
    serverOptions: { command: string },
    clientOptions: { initializationOptions: unknown },
  ) {
    state.command = serverOptions.command;
    state.initial = clientOptions.initializationOptions;
    let starting = false;
    return {
      /** Starts according to the test's explicit external-process outcome. */
      start: async () => {
        state.starts++;
        starting = true;
        try {
          await options.start?.();
        } finally {
          starting = false;
        }
      },
      /** Releases process ownership, rejecting startup overlap as LanguageClient does. */
      stop: async () => {
        if (starting) throw new Error('Cannot stop a client during startup');
        state.stops++;
        await options.stop?.();
      },
      /** Retains each production snapshot publication without deriving its expected value. */
      sendNotification: async (method: string, parameters: { settings: unknown }) => {
        notifications.push({ method, settings: parameters.settings });
      },
    };
  }

  const extensionPath = require.resolve('../src/extension');
  const productionRequire = createRequire(extensionPath);
  const exports: Partial<typeof import('../src/extension')> = {};
  runInNewContext(readFileSync(extensionPath, 'utf8'), {
    exports,
    /** Substitutes only APIs supplied by the editor and its external process adapter. */
    require: (name: string) => {
      if (name === 'vscode') return host;
      if (name === 'vscode-languageclient/node') return { LanguageClient: createClient };
      if (['node:child_process', 'child_process'].includes(name)) assert.fail('metadata must never execute a command');
      return productionRequire(name);
    },
    process: { platform: process.platform, env: { PATH: '' } },
    TextDecoder,
    AbortController,
  }, { filename: extensionPath });
  assert.ok(exports.activate);
  assert.ok(exports.deactivate);
  return {
    activate: exports.activate,
    deactivate: exports.deactivate,
    context: { subscriptions },
    errors,
    notifications,
    state,
    events,
  };
}

/**
 * Releases the current client and all caller-owned context registrations, even after shutdown failure.
 * Complexity: O(n) time and space in registrations.
 */
async function closeExtension(extension: ReturnType<typeof createExtension>) {
  try {
    await extension.deactivate();
  } finally {
    extension.context.subscriptions.splice(0).forEach((subscription) => subscription.dispose());
  }
}

/** Checks startup/refresh wire data and release using only subscription ownership. */
test('activation publishes its current snapshot and deactivation releases the client', async () => {
  const extension = createExtension();
  try {
    await extension.activate(extension.context);
    assert.equal(extension.state.command, process.execPath);
    assert.deepEqual(extension.state.initial, { moduleSources: [], checkingEnvironment: null });
    assert.deepEqual(extension.notifications, [{
      method: 'workspace/didChangeConfiguration',
      settings: { moduleSources: [], checkingEnvironment: null },
    }]);
    assert.equal(extension.state.starts, 1);
    assert.equal(extension.state.watchers, 1);
    assert.deepEqual(extension.errors, []);
    await extension.deactivate();
    assert.equal(extension.state.stops, 1);
  } finally {
    await closeExtension(extension);
  }
});

/** Waits for an observable asynchronous publication without relying on fixed IO timing. */
async function waitFor(predicate: () => boolean): Promise<void> {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (predicate()) return;
    await new Promise((resolve) => setTimeout(resolve, 5));
  }
  assert.fail('expected lifecycle publication');
}

/** Checks effective folder precedence, saved text, strict UTF-8 and recovery through real event wiring. */
test('environment events share complete source snapshots with effective folder configuration', async () => {
  const root = resolve(`.environment-extension-${randomUUID()}`);
  await mkdir(root);
  const file = join(root, 'environment.json');
  await writeFile(file, 'initial saved metadata');
  const configuration: {
    workspaceRoot: string; modules: Record<string, string>;
    environment: unknown; folderEnvironment: unknown;
  } = {
    workspaceRoot: root, modules: { app: 'app.adm2' },
    environment: { path: 'wrong.json', application: 'wrong', revision: '0' },
    folderEnvironment: { path: 'environment.json', application: 'host', revision: '1' },
  };
  await writeFile(join(root, 'app.adm2'), 'sheet app {}');
  const extension = createExtension(configuration);
  const uri = { toString: () => pathToFileURL(file).href };
  try {
    await extension.activate(extension.context);
    const snapshot = extension.state.initial as any;
    assert.deepEqual(snapshot.checkingEnvironment, {
      uri: pathToFileURL(file).href, text: 'initial saved metadata',
      expected: { application: 'host', revision: '1' },
    });
    assert.equal(snapshot.moduleSources[0].text, 'sheet app {}');
    let count = extension.notifications.length;
    await writeFile(file, 'saved replacement');
    extension.events.save!({ uri });
    await waitFor(() => extension.notifications.length > count);
    assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment.text, 'saved replacement');
    count = extension.notifications.length;
    await writeFile(file, new Uint8Array([0xff]));
    extension.events.change!(uri);
    await waitFor(() => extension.notifications.length > count);
    assert.ok('checkingEnvironmentError' in (extension.notifications.at(-1)!.settings as object));
    assert.equal((extension.notifications.at(-1)!.settings as any).moduleSources.length, 1);
    count = extension.notifications.length;
    await rm(file);
    extension.events.delete!(uri);
    await waitFor(() => extension.notifications.length > count);
    assert.ok('checkingEnvironmentError' in (extension.notifications.at(-1)!.settings as object));
    count = extension.notifications.length;
    await writeFile(file, 'recreated');
    extension.events.create!(uri);
    await waitFor(() => extension.notifications.length > count);
    assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment.text, 'recreated');
    count = extension.notifications.length;
    configuration.folderEnvironment = null;
    extension.events.configuration!({ affectsConfiguration: (key: string) => key === 'adam-lang.environment' });
    await waitFor(() => extension.notifications.length > count);
    assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment, null);
    count = extension.notifications.length;
    extension.events.change!(uri);
    await new Promise((resolve) => setImmediate(resolve));
    assert.equal(extension.notifications.length, count, 'removed metadata no longer owns dependency events');
    count = extension.notifications.length;
    await writeFile(join(root, 'app.adm2'), 'sheet changed {}');
    extension.events.save!({ uri: { toString: () => pathToFileURL(join(root, 'app.adm2')).href } });
    await waitFor(() => extension.notifications.length > count);
    assert.equal((extension.notifications.at(-1)!.settings as any).moduleSources[0].text, 'sheet changed {}');
    count = extension.notifications.length;
    extension.events.configuration!({ affectsConfiguration: (key: string) => key === 'adam-lang.environment' });
    await waitFor(() => extension.notifications.length > count);
    assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment, null);
  } finally {
    await closeExtension(extension);
    await rm(root, { recursive: true, force: true });
  }
});

/** Rejects sharing an application's environment across unrelated workspace roots. */
test('multi-root metadata rejection sends a visible failure rather than bundled success', async () => {
  const extension = createExtension({
    workspaceRoot: '/workspace', workspaceFolderCount: 2,
    environment: { path: 'environment.json', application: 'host', revision: '1' },
  });
  try {
    await extension.activate(extension.context);
    assert.match((extension.state.initial as any).checkingEnvironmentError, /multi-root/);
    assert.ok(extension.errors.some((error) => error.includes('multi-root')));
  } finally { await closeExtension(extension); }
});

for (const workspaceRoots of [['/bundled', '/application'], ['/application', '/bundled']]) {
  /** Rejects any effective application choice at startup and refresh regardless of folder order. */
  test(`distinct multi-root choices reject application metadata with ${workspaceRoots[0]} first`, async () => {
    const application = { path: 'environment.json', application: 'host', revision: '1' };
    const folderEnvironments: Record<string, unknown> = { '/bundled': null, '/application': application };
    const extension = createExtension({
      workspaceRoots, environment: application, folderEnvironments,
      readSource: async () => { assert.fail('multi-root application rejection must not read an artifact'); },
    });
    try {
      await extension.activate(extension.context);
      assert.match((extension.state.initial as any).checkingEnvironmentError, /multi-root/);
      assert.equal('checkingEnvironment' in (extension.state.initial as object), false);
      assert.ok(extension.errors.some((error) => error.includes('multi-root')));
      let count = extension.notifications.length;
      folderEnvironments['/application'] = null;
      extension.events.configuration!({ affectsConfiguration: (key: string) => key === 'adam-lang.environment' });
      await waitFor(() => extension.notifications.length > count);
      assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment, null);
      count = extension.notifications.length;
      folderEnvironments['/application'] = application;
      extension.events.configuration!({ affectsConfiguration: (key: string) => key === 'adam-lang.environment' });
      await waitFor(() => extension.notifications.length > count);
      const refreshed = extension.notifications.at(-1)!.settings as any;
      assert.match(refreshed.checkingEnvironmentError, /multi-root/);
      assert.equal('checkingEnvironment' in refreshed, false);
      assert.deepEqual(refreshed.moduleSources, []);
    } finally { await closeExtension(extension); }
  });
}

/** Preserves bundled startup when every folder explicitly overrides an application setting with null. */
test('all-null distinct roots retain bundled startup despite lower-scope application configuration', async () => {
  const extension = createExtension({
    workspaceRoots: ['/first', '/second'],
    environment: { path: 'environment.json', application: 'host', revision: '1' },
    folderEnvironments: { '/first': null, '/second': null },
    readSource: async () => { assert.fail('bundled configuration must not read an artifact'); },
  });
  try {
    await extension.activate(extension.context);
    assert.equal((extension.state.initial as any).checkingEnvironment, null);
    assert.deepEqual(extension.errors, []);
  } finally { await closeExtension(extension); }
});

/** Checks that shutdown during metadata IO cannot construct a client or install watchers. */
test('deactivation during initial metadata loading suppresses all later startup effects', async () => {
  const root = resolve(`.environment-cancel-${randomUUID()}`);
  await mkdir(root);
  const file = join(root, 'environment.json');
  await writeFile(file, 'saved');
  const gate = createGate();
  const began = createGate();
  const extension = createExtension({
    workspaceRoot: root,
    environment: { path: 'environment.json', application: 'host', revision: '1' },
    readSource: async () => { began.open(); await gate.promise; return new TextEncoder().encode('saved'); },
  });
  try {
    const activation = extension.activate(extension.context);
    await began.promise;
    await extension.deactivate();
    gate.open();
    await activation;
    assert.equal(extension.state.starts, 0);
    assert.equal(extension.state.watchers, 0);
    assert.deepEqual(extension.notifications, []);
    assert.deepEqual(extension.errors, []);
  } finally {
    gate.open();
    await closeExtension(extension);
    await rm(root, { recursive: true, force: true });
  }
});

/** Checks that post-startup loading closes the saved-metadata race before event registration. */
test('startup rechecks metadata changed while the language client was starting', async () => {
  const root = resolve(`.environment-startup-${randomUUID()}`);
  await mkdir(root);
  const file = join(root, 'environment.json');
  await writeFile(file, 'before startup');
  const extension = createExtension({
    workspaceRoot: root,
    environment: { path: 'environment.json', application: 'host', revision: '1' },
    start: async () => { await writeFile(file, 'during startup'); },
  });
  try {
    await extension.activate(extension.context);
    assert.equal((extension.state.initial as any).checkingEnvironment.text, 'before startup');
    assert.equal((extension.notifications.at(-1)!.settings as any).checkingEnvironment.text, 'during startup');
  } finally {
    await closeExtension(extension);
    await rm(root, { recursive: true, force: true });
  }
});

/** Checks automatic discovery failure tells the user how to supply the missing executable. */
test('activation reports an unavailable automatic server without starting a client', async () => {
  const extension = createExtension({ configuredPath: '' });
  await extension.activate(extension.context);
  assert.equal(extension.state.starts, 0);
  assert.equal(extension.state.watchers, 0);
  assert.equal(extension.errors.length, 1);
  assert.match(extension.errors[0], /could not find.*adam-lsp/);
  assert.ok(extension.errors[0].includes('cargo build -p adam-lsp'));
  assert.equal(extension.deactivate(), undefined);
});

/** Checks an unavailable configured executable remains an error rather than a fallback launch. */
test('activation reports a missing configured server without starting a client', async () => {
  const missing = join(tmpdir(), randomUUID(), 'adam-lsp');
  const extension = createExtension({ configuredPath: missing });
  await extension.activate(extension.context);
  assert.equal(extension.state.starts, 0);
  assert.equal(extension.state.watchers, 0);
  assert.equal(extension.errors.length, 1);
  assert.match(extension.errors[0], /configured.*serverPath/);
  assert.ok(extension.errors[0].includes(missing));
  assert.equal(extension.deactivate(), undefined);
});

/** Checks failed startup reports its cause, releases the client and installs no watcher. */
test('activation reports and closes a client whose startup fails', async () => {
  const extension = createExtension({
    start: async () => { throw new Error('test server startup failed'); },
  });
  try {
    await extension.activate(extension.context);
    assert.equal(extension.state.starts, 1);
    assert.equal(extension.state.stops, 1);
    assert.equal(extension.state.watchers, 0);
    assert.deepEqual(extension.notifications, []);
    assert.equal(extension.errors.length, 1);
    assert.match(extension.errors[0], /test server startup failed/);
  } finally {
    await closeExtension(extension);
  }
});

/** Checks a shutdown failure propagates through the public lifetime boundary. */
test('deactivation propagates a language client shutdown failure', async () => {
  const extension = createExtension({
    stop: async () => { throw new Error('test server shutdown failed'); },
  });
  try {
    await extension.activate(extension.context);
    await assert.rejects(async () => extension.deactivate(), /test server shutdown failed/);
  } finally {
    await closeExtension(extension);
  }
});

/** Checks a released initial load cannot start a server after its owner has closed. */
test('deactivation during initial source IO prevents subsequent startup', { timeout: 5_000 }, async () => {
  const directory = await mkdtemp(join(tmpdir(), 'adam-extension-'));
  const source = join(directory, 'example.adm2');
  const entered = createGate();
  const complete = createGate();
  let extension: ReturnType<typeof createExtension> | undefined;
  let activation: Promise<void> | undefined;
  try {
    await writeFile(source, 'sheet example {}');
    let sourceRead = false;
    extension = createExtension({
      workspaceRoot: directory,
      modules: { example: 'example.adm2' },
      readSource: async (file) => {
        sourceRead = true;
        entered.open();
        await complete.promise;
        return readFile(file);
      },
    });
    activation = extension.activate(extension.context);
    await Promise.race([entered.promise, activation]);
    assert.ok(sourceRead, 'The fixture must reach the initial source IO boundary');
    const shutdown = extension.deactivate();
    complete.open();
    await Promise.all([activation, shutdown]);
    assert.equal(extension.state.starts, 0);
    assert.equal(extension.state.watchers, 0);
    assert.deepEqual(extension.notifications, []);
    assert.deepEqual(extension.errors, []);
  } finally {
    complete.open();
    try {
      await activation;
    } finally {
      try {
        if (extension) await closeExtension(extension);
      } finally {
        await rm(directory, { recursive: true, force: true });
      }
    }
  }
});

/** Checks a finishing startup cannot register listeners or publish after its owner closes. */
test('deactivation during startup suppresses event registration and refresh', { timeout: 5_000 }, async () => {
  const entered = createGate();
  const complete = createGate();
  const extension = createExtension({
    start: async () => {
      entered.open();
      await complete.promise;
    },
  });
  const activation = extension.activate(extension.context);
  try {
    await Promise.race([entered.promise, activation]);
    assert.equal(extension.state.starts, 1, 'The fixture must reach client startup');
    const shutdown = extension.deactivate();
    complete.open();
    await Promise.all([activation, shutdown]);
    assert.equal(extension.state.watchers, 0);
    assert.deepEqual(extension.notifications, []);
    assert.deepEqual(extension.errors, []);
  } finally {
    complete.open();
    try {
      await activation;
    } finally {
      await closeExtension(extension);
    }
  }
});
