/// Updating a saved app from the page it was saved from: one place, so the
/// Apps page, the app's own window and the "Update app" bar in a chat all
/// send the same declaration.

import { declaredCapabilities, declaredHosts, declaredInputs } from '../artifacts/networkHosts';
import { getArtifact, getArtifactContentBytes, updateAppFromArtifact } from '../ipc/client';
import type { AppSummary } from '../ipc/contracts';

/** The HTML of an artifact, inline or file-backed. */
export async function artifactHtml(artifactId: string): Promise<string> {
  const artifact = await getArtifact(artifactId);
  if (artifact?.contentText != null) return artifact.contentText;
  const bytes = await getArtifactContentBytes(artifactId);
  return new TextDecoder().decode(new Uint8Array(bytes));
}

/** Copy the source page into the app (bumping its version). Throws when the
 *  app has no source page or the update fails. */
export async function updateAppFromSource(app: Pick<AppSummary, 'id' | 'sourceArtifactId'>): Promise<AppSummary> {
  if (!app.sourceArtifactId) throw new Error('This app has no page in a chat to update from.');
  const html = await artifactHtml(app.sourceArtifactId);
  return updateAppFromArtifact(
    app.id,
    declaredHosts(html).map((d) => d.origin),
    declaredCapabilities(html),
    declaredInputs(html),
  );
}
