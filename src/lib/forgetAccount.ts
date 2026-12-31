// What of an account stays in the browser after its login. Nothing of it may be there for whoever
// uses the tab next; what the account needs again, when it returns, is kept until another one does.

export interface KeyStore {
  readonly length: number;
  key(index: number): string | null;
  removeItem(key: string): void;
}

export const UI_STATE_KEY = 'ahq.ui.v1';
export const NOTIFIED_KEY = 'ahq.notified.v1';
export const DRAFTS_KEY = 'ahq.drafts.v1';
export const SENDS_KEY = 'ahq.sends.v1';
const UNANSWERED = 'ahq.unanswered.';

/** The view (which session, which panels) and what was already announced. */
export function forgetView(session: KeyStore, local: KeyStore): void {
  session.removeItem(UI_STATE_KEY);
  session.removeItem(DRAFTS_KEY);
  session.removeItem(SENDS_KEY);
  local.removeItem(NOTIFIED_KEY);
}

/**
 * Instructions sent and never answered carry their text. They protect their own account from
 * sending twice (E04.06), so a login that only ran out keeps them: they go on a logout, or when
 * another account (`keep`) signs in.
 */
export function forgetUnanswered(local: KeyStore, keep?: string): void {
  const gone: string[] = [];
  for (let i = 0; i < local.length; i++) {
    const key = local.key(i);
    if (key?.startsWith(UNANSWERED) && key !== `${UNANSWERED}${keep}`) gone.push(key);
  }
  for (const key of gone) local.removeItem(key);
}
