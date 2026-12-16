// The revision belongs to the last acknowledged write in this window.
// A failed write invalidates queued edits until the user reloads the file.
export class StorageSession {
  private pending = Promise.resolve();

  private revision: string;

  constructor(revision: string) {
    this.revision = revision;
  }

  save<T>(write: (revision: string) => Promise<{ value: T; revision: string }>): Promise<T> {
    const result = this.pending.then(async () => {
      if (!this.revision) throw new Error('data_conflict');
      const saved = await write(this.revision);
      this.revision = saved.revision;
      return saved.value;
    });
    this.pending = result.then(() => {}, error => {
      // Invalid input is rejected before the storage transaction starts.
      if (error !== 'invalid_override') this.revision = '';
    });
    return result;
  }
}
