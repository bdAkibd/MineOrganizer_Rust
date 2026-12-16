import test from 'node:test';
import assert from 'node:assert/strict';
import { StorageSession } from '../src/lib/storageSession.ts';

test('queued saves use the previous acknowledgement, even for rapid edits', async () => {
  const session = new StorageSession('initial');
  const seen = [];
  const save = value => session.save(async revision => {
    seen.push(revision);
    await Promise.resolve();
    return { value, revision: value };
  });
  assert.deepEqual(await Promise.all([save('a'), save('b'), save('c')]), ['a', 'b', 'c']);
  assert.deepEqual(seen, ['initial', 'a', 'b']);
});

test('a conflict blocks later writes until the file is reloaded', async () => {
  const session = new StorageSession('stale');
  const first = session.save(async () => { throw new Error('data_conflict'); });
  const queued = session.save(() => assert.fail('must not write'));
  await assert.rejects(first, /data_conflict/);
  await assert.rejects(queued, /data_conflict/);
});

test('invalid input leaves the last acknowledged revision usable', async () => {
  const session = new StorageSession('current');
  await assert.rejects(session.save(async () => { throw 'invalid_override'; }), /invalid_override/);
  const applied = await session.save(async revision => ({ value: revision, revision: 'next' }));
  assert.equal(applied, 'current');
});
