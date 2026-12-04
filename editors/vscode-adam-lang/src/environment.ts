import { errorMessage, ModuleSourceLoader, ModuleSourceOptions, ModuleSourceSnapshot } from './moduleSources';

/**
 * Supplies VS Code's effective environment choice and the module loader's contained IO.
 * The provider owns configuration precedence; the loader never discovers configuration.
 * Example: { environment: null, workspaceFolderCount: 1, workspaceRoot, toUri, realPath, readText }.
 */
export interface EnvironmentOptions extends Omit<ModuleSourceOptions, 'modules'> {
  /** Contains the effective environment object or null for bundled checking. */
  readonly environment: unknown;
  /** Counts the open workspace folders for the single-application session boundary. */
  readonly workspaceFolderCount: number;
  /** Reads the approved target and rejects invalid UTF-8 rather than replacing bytes. */
  readonly readText: (absolutePath: string) => Promise<string>;
}

/** Pins one saved artifact to an application-owned checking-contract revision. */
interface EnvironmentConfiguration {
  /** Identifies an explicitly configured workspace-relative artifact. */
  readonly path: string;
  /** Pins the application's stable identity exactly. */
  readonly application: string;
  /** Pins the application's checking-contract revision exactly. */
  readonly revision: string;
}

/**
 * Owns saved artifact text and its expected identity, never host bindings or callbacks.
 * Example: { uri: "file:///repo/env.json", text: "{}", expected: { application: "host", revision: "1" } }.
 */
export interface CheckingEnvironmentSnapshot {
  /** Identifies the lexical artifact owner without requesting server-side IO. */
  readonly uri: string;
  /** Contains the complete saved UTF-8 JSON text. */
  readonly text: string;
  /** Pins the identity expected by the importing server. */
  readonly expected: { readonly application: string; readonly revision: string };
}

/**
 * Explicitly selects bundled checking, a whole imported environment, or a load failure.
 * Example: { checkingEnvironment: null }.
 */
export type EnvironmentSnapshot =
  | { readonly checkingEnvironment: CheckingEnvironmentSnapshot | null }
  | { readonly checkingEnvironmentError: string };

/**
 * Supplies both independent choices in every refresh, including explicit removal.
 * Example: { moduleSources: [], checkingEnvironment: null }.
 */
export type SessionSnapshot = ModuleSourceSnapshot & EnvironmentSnapshot;

/**
 * Validates effective configuration without IO or application execution.
 * Rejects unsupported multi-root application sessions and malformed identities.
 * Time/space: O(n) configured string bytes.
 * Example: resolveEnvironmentConfiguration({ ...io, environment: null, workspaceFolderCount: 0 }).
 */
export function resolveEnvironmentConfiguration(options: EnvironmentOptions): EnvironmentConfiguration | null {
  const value = options.environment;
  if (value === null || value === undefined) return null;
  if (options.workspaceFolderCount > 1) {
    throw new Error('adam-lang.environment does not support multi-root application sessions; open one project folder');
  }
  if (!options.workspaceRoot) throw new Error('adam-lang.environment requires an open workspace folder');
  if (typeof value !== 'object' || Array.isArray(value) ||
      Object.keys(value).some((key) => !['path', 'application', 'revision'].includes(key))) {
    throw new Error('adam-lang.environment requires path, application and revision strings');
  }
  const fields = value as Record<string, unknown>;
  for (const name of ['path', 'application', 'revision']) {
    if (typeof fields[name] !== 'string' || !(fields[name] as string).trim()) {
      throw new Error(`adam-lang.environment.${name} must be a nonempty string`);
    }
  }
  return { path: fields.path as string, application: fields.application as string, revision: fields.revision as string };
}

/**
 * Owns artifact recovery dependencies through the shared contained-path loader.
 * Loading never executes a command, initializes an application, or loads a native library.
 * Calls must not overlap. Configuration changes prune removed canonical aliases.
 * Retained space: O(p) configured/canonical path bytes.
 * Example: const environment = new EnvironmentLoader(currentOptions); await environment.load().
 */
export class EnvironmentLoader {
  private readonly sources: ModuleSourceLoader;

  /** Retains the effective-options provider and creates one canonical ownership adapter. */
  constructor(private readonly currentOptions: () => EnvironmentOptions) {
    this.sources = new ModuleSourceLoader(() => this.sourceOptions(this.currentOptions()));
  }

  /**
   * Reads saved, strictly decoded text after lexical and canonical containment checks.
   * Rejects configuration, containment and IO failures; no failed load becomes bundled success.
   * Time/space: O(p + t) path/source bytes plus IO.
   * Example: const snapshot = await environment.load().
   */
  async load(): Promise<CheckingEnvironmentSnapshot | null> {
    const options = this.currentOptions();
    const configuration = resolveEnvironmentConfiguration(options);
    try {
      const records = await this.sources.load(this.sourceOptions(options));
      if (configuration === null) return null;
      return {
        uri: records[0].uri, text: records[0].text,
        expected: { application: configuration.application, revision: configuration.revision },
      };
    } catch (error: unknown) {
      throw new Error(`Cannot load adam-lang.environment (${configuration?.path ?? 'bundled'}): ${errorMessage(error)}; correct the setting or regenerate the artifact`);
    }
  }

  /**
   * Selects lexical/canonical dependencies, ancestor replacement and unresolved recovery events.
   * Invalid configuration selects no file events; configuration events still trigger reload.
   * Time: shared dependency selection O(p * d) for path bytes p and depth d.
   * Example: environment.isDependencyUri("file:///repo/.adam/environment.json").
   */
  isDependencyUri(uri: string): boolean {
    return this.sources.isSource(uri);
  }

  /**
   * Converts one validated choice to the shared path loader without inventing file discovery.
   * Time/space: O(n) configured string bytes.
   */
  private sourceOptions(options: EnvironmentOptions): ModuleSourceOptions {
    const configuration = resolveEnvironmentConfiguration(options);
    return { ...options, modules: configuration === null ? {} : { environment: configuration.path } };
  }
}

/**
 * Loads both independent choices even if one fails, retaining every recovery dependency.
 * Returns a fully specified snapshot; errors never substitute empty source text.
 * Time/space: the source and artifact loaders' combined costs.
 * Example: const snapshot = await loadSessionSnapshot(sources, environment).
 */
export async function loadSessionSnapshot(
  sources: Pick<ModuleSourceLoader, 'load'>,
  environment: Pick<EnvironmentLoader, 'load'>,
): Promise<SessionSnapshot> {
  let sourceSnapshot: ModuleSourceSnapshot;
  let environmentSnapshot: EnvironmentSnapshot;
  try { sourceSnapshot = { moduleSources: await sources.load() }; }
  catch (error: unknown) {
    const message = errorMessage(error);
    sourceSnapshot = { moduleSourcesError: message };
  }
  try { environmentSnapshot = { checkingEnvironment: await environment.load() }; }
  catch (error: unknown) {
    const message = errorMessage(error);
    environmentSnapshot = { checkingEnvironmentError: message };
  }

  return { ...sourceSnapshot, ...environmentSnapshot };
}

/**
 * Returns actionable failures only from an accepted complete snapshot.
 * Time/space: O(1), borrowing immutable strings from the supplied value.
 * Example: snapshotErrors({ moduleSources: [], checkingEnvironment: null }) returns [].
 */
export function snapshotErrors(snapshot: SessionSnapshot): readonly string[] {
  return [
    ...('moduleSourcesError' in snapshot ? [snapshot.moduleSourcesError] : []),
    ...('checkingEnvironmentError' in snapshot ? [snapshot.checkingEnvironmentError] : []),
  ];
}
