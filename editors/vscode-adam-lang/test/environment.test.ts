import assert from 'node:assert/strict';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import { EnvironmentLoader, EnvironmentOptions, loadSessionSnapshot, snapshotErrors } from '../src/environment';
import { createSnapshotRefresh } from '../src/moduleSources';

/** Supplies explicit effective configuration and contained IO without a process adapter. */
function options(environment: unknown = { path: '.adam/environment.json', application: 'host', revision: '1' }): EnvironmentOptions {
  return {
    environments: [environment], workspaceRoot: '/workspace',
    toUri: (file) => pathToFileURL(file).href,
    realPath: async (file) => file,
    readText: async () => '{"saved":true}',
  };
}

test('absent application configuration selects bundled checking explicitly', async () => {
  const loader = new EnvironmentLoader(() => options(null));
  assert.equal(await loader.load(), null);
  assert.equal(loader.isDependencyUri('file:///workspace/app.adm2'), false);
});

test('loader pins identity and lexical ownership while reading approved canonical text', async () => {
  let read = '';
  const loader = new EnvironmentLoader(() => ({
    ...options(),
    realPath: async (file: string) => file === '/workspace' ? '/physical' : '/physical/export.json',
    readText: async (file: string) => { read = file; return 'saved metadata'; },
  }));
  assert.deepEqual(await loader.load(), {
    uri: 'file:///workspace/.adam/environment.json', text: 'saved metadata',
    expected: { application: 'host', revision: '1' },
  });
  assert.equal(read, '/physical/export.json');
  for (const uri of ['file:///workspace/.adam/environment.json', 'file:///physical/export.json', 'file:///workspace/export.json']) {
    assert.equal(loader.isDependencyUri(uri), true, uri);
  }
  assert.equal(loader.isDependencyUri('file:///workspace/other.json'), false);
});

test('configuration and containment errors never read an unapproved artifact', async () => {
  for (const environment of [
    {}, [], 'export.json', { path: '/outside/file', application: 'host', revision: '1' },
    { path: '../escape', application: 'host', revision: '1' },
    { path: 'file', application: '', revision: '1' },
    { path: 'file', application: 'host', revision: '' },
  ]) {
    const loader = new EnvironmentLoader(() => ({ ...options(environment),
      readText: async () => { assert.fail('invalid configuration must not read'); },
    }));
    await assert.rejects(loader.load(), /environment|workspace/);
  }
  const loader = new EnvironmentLoader(() => ({ ...options(),
    realPath: async (file: string) => file === '/workspace' ? file : '/outside/private.json',
    readText: async () => { assert.fail('canonical escape must not read'); },
  }));
  await assert.rejects(loader.load(), /inside the workspace/);
});

test('multi-root application sessions fail explicitly but bundled sessions remain supported', async () => {
  const loader = new EnvironmentLoader(() => ({ ...options(), environments: [options().environments[0], null] }));
  await assert.rejects(loader.load(), /multi-root/);
  assert.equal(await new EnvironmentLoader(() => ({ ...options(null), environments: [null, null] })).load(), null);
});

/** Rejects an application selected by any effective folder without reading or selecting its artifact. */
test('all effective folder choices participate in the single-application boundary', async () => {
  const application = options().environments[0];
  for (const environments of [[null, application], [application, null], [undefined, application]]) {
    const loader = new EnvironmentLoader(() => ({
      ...options(), environments,
      readText: async () => { assert.fail('unsupported application configuration must not read'); },
    }));
    await assert.rejects(loader.load(), /multi-root/);
  }
  for (const environments of [[], [null, undefined], [undefined, null]]) {
    const loader = new EnvironmentLoader(() => ({ ...options(), environments }));
    assert.equal(await loader.load(), null);
  }
});

test('failed resolution and read retain recovery dependencies and retargeting prunes old aliases', async () => {
  let target = '/workspace/first.json';
  let missing = true;
  let unreadable = false;
  const loader = new EnvironmentLoader(() => ({
    ...options(),
    realPath: async (file: string) => {
      if (file === '/workspace') return file;
      if (missing) throw new Error('deleted');
      return target;
    },
    readText: async () => { if (unreadable) throw new Error('invalid UTF-8'); return 'recreated'; },
  }));
  await assert.rejects(loader.load(), /deleted/);
  assert.equal(loader.isDependencyUri('file:///workspace/recovery'), true);
  missing = false;
  await loader.load();
  missing = true;
  await assert.rejects(loader.load(), /deleted/);
  assert.equal(loader.isDependencyUri('file:///workspace/first.json'), true);
  missing = false;
  target = '/workspace/second.json';
  unreadable = true;
  await assert.rejects(loader.load(), /UTF-8/);
  assert.equal(loader.isDependencyUri('file:///workspace/second.json'), true);
  assert.equal(loader.isDependencyUri('file:///workspace/first.json'), false);
  unreadable = false;
  assert.equal((await loader.load())?.text, 'recreated');
});

test('superseded complete snapshots never publish obsolete environment text', async () => {
  let release!: () => void;
  let began!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const started = new Promise<void>((resolve) => { began = resolve; });
  let loads = 0;
  const publications: string[] = [];
  const refresh = createSnapshotRefresh(async () => {
    if (++loads === 1) { began(); await gate; return 'obsolete'; }
    return 'current';
  }, async (value) => { publications.push(value); }, assert.fail, String);
  const first = refresh();
  await started;
  const second = refresh();
  release();
  await Promise.all([first, second]);
  assert.deepEqual(publications, ['current']);
  refresh.dispose();
});

test('removing environment configuration prunes canonical event ownership', async () => {
  let environment: unknown = { path: 'environment.json', application: 'host', revision: '1' };
  const loader = new EnvironmentLoader(() => options(environment));
  await loader.load();
  assert.equal(loader.isDependencyUri('file:///workspace/environment.json'), true);
  environment = null;
  assert.equal(await loader.load(), null);
  assert.equal(loader.isDependencyUri('file:///workspace/environment.json'), false);
});

test('source failures cannot suppress metadata recovery dependencies or either failure channel', async () => {
  let environmentLoads = 0;
  const snapshot = await loadSessionSnapshot(
    { load: async () => { throw new Error('module deleted'); } },
    { load: async () => { environmentLoads++; throw new Error('artifact deleted'); } },
  );
  assert.equal(environmentLoads, 1);
  assert.deepEqual(snapshot, { moduleSourcesError: 'module deleted', checkingEnvironmentError: 'artifact deleted' });
  assert.deepEqual(snapshotErrors(snapshot), ['module deleted', 'artifact deleted']);
  const complete = await loadSessionSnapshot(
    { load: async () => [] }, { load: async () => null },
  );
  assert.deepEqual(complete, { moduleSources: [], checkingEnvironment: null });
  assert.deepEqual(snapshotErrors(complete), []);
});

test('superseded failed loads cannot report stale errors and queued work stays serialized', async () => {
  let release!: () => void;
  let began!: () => void;
  const gate = new Promise<void>((resolve) => { release = resolve; });
  const started = new Promise<void>((resolve) => { began = resolve; });
  let loads = 0;
  const publications: string[] = [];
  const errors: string[] = [];
  const refresh = createSnapshotRefresh(async () => {
    if (++loads === 1) { began(); await gate; throw new Error('obsolete error'); }
    return 'recovered';
  }, async (value) => { publications.push(value); }, (error) => { errors.push(error); }, String);
  const first = refresh();
  await started;
  const next = refresh();
  assert.equal(loads, 1);
  release();
  await Promise.all([first, next]);
  assert.deepEqual(publications, ['recovered']);
  assert.deepEqual(errors, []);
  refresh.dispose();
});

test('disposal reentered from typed failure reporting prevents the subsequent publication', async () => {
  const publications: unknown[] = [];
  const errors: string[] = [];
  const refresh = createSnapshotRefresh(
    async () => ({ moduleSources: [], checkingEnvironmentError: 'artifact missing' }),
    async (snapshot) => { publications.push(snapshot); },
    (message) => { errors.push(message); refresh.dispose(); },
    (message) => ({ moduleSources: [], checkingEnvironmentError: message }),
    snapshotErrors,
  );
  await refresh();
  assert.deepEqual(errors, ['artifact missing']);
  assert.deepEqual(publications, []);
});
