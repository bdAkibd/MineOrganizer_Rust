import test from 'node:test';
import assert from 'node:assert/strict';
import { bundledCatalog, latestRelease, detectedVersion, searchVersion } from '../src/lib/minecraftVersions.ts';

test('a later RC never replaces a stable default or the user selection', () => {
  const versions = [
    { type: 'snapshot', version: '40.2-rc-1', date: '2040-04-04T00:00:00Z' },
    { type: 'release', version: '40.1', date: '2040-01-02T00:00:00Z' },
    { type: 'release', version: '40.1.1', date: '2040-01-10T00:00:00Z' },
  ];
  const release = latestRelease(versions);
  assert.equal(release, '40.1.1');
  assert.equal(searchVersion(null, null, release), release);
  assert.equal(searchVersion(null, '1.20.1', release), '1.20.1');
  assert.equal(searchVersion('all', '1.20.1', release), 'all');
  assert.equal(searchVersion('24w14a', '1.20.1', release), '24w14a');
  assert.equal(searchVersion(null, 'Not detected', release), release);
  assert.equal(detectedVersion('Multiple versions (2)'), null);
  assert.equal(detectedVersion('26.4-snapshot-7'), '26.4-snapshot-7');
});

test('the offline catalog includes release and historical IDs', () => {
  const ids = new Set(bundledCatalog.versions.map(v => v.version));
  assert.equal(ids.size, bundledCatalog.versions.length);
  for (const id of ['1.20.1', '26.4', '26.4-snapshot-7', '24w14a', 'a1.2.6', 'b1.8.1']) {
    assert.ok(ids.has(id), id);
  }
});
