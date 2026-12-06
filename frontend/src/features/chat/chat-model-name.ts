import m from 'mithril';
import type { FileManagerClient } from '../../api/client/file-manager-client';

/** How long a looked-up name is trusted before the next draw asks again. */
const REFRESH_AFTER_MS = 5_000;

type Source = () => Promise<string | undefined>;

let source: Source | undefined;
let cached: string | undefined;
let refreshedAt = 0;
let loading = false;

/** The model the chat role currently answers with: its own choice, else its profile's model. */
export async function loadChatModelName(client: FileManagerClient): Promise<string | undefined> {
  const roles = await client.listLlmRoles();
  const assignment = roles.chat;
  if (assignment === undefined || assignment === null) return undefined;
  const chosen = assignment.model?.trim();
  if (chosen) return chosen;
  const profile = (await client.listLlmProfiles()).find(
    (candidate) => candidate.id === assignment.profileId,
  );
  return profile?.model;
}

/** Registered once by the app shell, so every status bar can name the model without a client. */
export function configureChatModelName(load: Source | undefined): void {
  source = load;
  cached = undefined;
  refreshedAt = 0;
}

/**
 * The chat model's name for a status bar. Answers from the last lookup and, when that is stale,
 * looks again in the background and redraws if the name changed (a `/model` switch, Settings).
 */
export function chatModelName(): string | undefined {
  const now = Date.now();
  if (source !== undefined && !loading && now - refreshedAt > REFRESH_AFTER_MS) {
    loading = true;
    refreshedAt = now;
    void source()
      .then((name) => {
        if (name === cached) return;
        cached = name;
        m.redraw();
      })
      .catch(() => undefined)
      .finally(() => {
        loading = false;
      });
  }
  return cached;
}
