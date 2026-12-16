import test from 'node:test';
import assert from 'node:assert/strict';
import { LatestRequest, installFile, matchingVersions } from '../src/lib/modrinthSelection.ts';

const file = { filename: 'example.jar', sha1: 'a'.repeat(40), url: 'https://example.org/mod.jar', size: 12 };
const version = {
  project_id: 'p', date_published: '2026-03-01T00:00:00Z',
  game_versions: ['1.20.1'], loaders: ['fabric'], files: [file],
};

test('quick install never widens the target and ignores unusable downloads', () => {
  const versions = [
    { ...version, loaders: ['forge', 'neoforge'] },
    { ...version, game_versions: ['1.21.1', '26.4'] },
    { ...version, project_id: 'other' },
    { ...version, files: [{ ...file, filename: 'mod-sources.jar' }] },
    { ...version, files: [] },
  ];
  assert.deepEqual(matchingVersions(versions, 'p', 'fabric', '1.20.1'), []);
  assert.equal(matchingVersions(versions, 'p', 'all', 'all').length, 2);
  assert.equal(installFile({ ...version, files: [{ ...file, filename: 'x.zip', primary: true }, file] }), file);
  const old = { ...version, date_published: '2020-03-01T00:00:00Z' };
  assert.equal(matchingVersions([old, version], 'p', 'Fabric', '1.20.1')[0], version);
});

test('out-of-order responses cannot override the latest results, errors or loading indicator', async () => {
  const requests = new LatestRequest();
  let view = '', busy = false;
  async function search(response) {
    const current = requests.begin();
    busy = true;
    try {
      const result = await response;
      if (current()) view = result;
    } catch {
      if (current()) view = 'error';
    } finally {
      if (current()) busy = false;
    }
  }
  const first = Promise.withResolvers(), second = Promise.withResolvers(), last = Promise.withResolvers();
  const results = [search(first.promise), search(second.promise), search(last.promise)];
  second.reject(new Error('offline'));
  await results[1];
  assert.ok(busy);
  assert.equal(view, '');
  last.resolve('26.4');
  await results[2];
  first.resolve('1.20.1');
  await results[0];
  assert.equal(view, '26.4');
  assert.equal(busy, false);
});
