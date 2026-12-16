import type { ModrinthVersion } from './types';

// Shared by requests that write to the same state, including after a tab switch.
export class LatestRequest {
  private sequence = 0;

  begin() {
    const id = ++this.sequence;
    return () => this.sequence === id;
  }
}

export function installFile(version: ModrinthVersion) {
  const jars = version.files.filter(file => file.size > 0 && file.url && (file.sha1 || file.sha512) &&
    /\.jar$/i.test(file.filename) && !/-(sources|javadoc)\.jar$/i.test(file.filename));
  return jars.find(file => file.primary) ?? jars[0];
}

export function matchingVersions(versions: ModrinthVersion[], project: string, loader: string, game: string) {
  return versions.filter(version =>
    version.project_id === project &&
    (game === 'all' || version.game_versions.includes(game)) &&
    (loader === 'all' || version.loaders.some(l => l.toLowerCase() === loader.toLowerCase())) &&
    installFile(version)
  ).sort((a, b) => Date.parse(b.date_published) - Date.parse(a.date_published));
}
