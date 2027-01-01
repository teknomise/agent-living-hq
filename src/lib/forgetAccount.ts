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
/** Whose view, drafts and sent instructions this tab holds. */
export const OWNER_KEY = 'ahq.tab-account.v1';
const UNANSWERED = 'ahq.unanswered.';

/** The view (which session, which panels) and what was already announced. */
export function forgetView(session: KeyStore, local: KeyStore): void {
  session.removeItem(UI_STATE_KEY);
  session.removeItem(DRAFTS_KEY);
  session.removeItem(SENDS_KEY);
  local.removeItem(NOTIFIED_KEY);
}

/**
 * Whose view this tab holds, from before a reload or a login that ran out; it is `principal`'s now.
 * A storage that takes no more is emptied first, and still says whose it was. One that takes
 * nothing says nothing: starting over would then never end.
 *
 * `''`: it holds words of an account that nobody named (a tab from before the name was kept). They
 * are dropped, and the caller starts over.
 */
export function tabAccount(
  session: KeyStore & { getItem(key: string): string | null; setItem(key: string, value: string): void },
  local: KeyStore,
  principal: string,
): string | null {
  let before: string | null = null;
  try {
    before = session.getItem(OWNER_KEY);
    session.setItem(OWNER_KEY, principal);
    // Drafts and instructions, not the view: every page writes that one as it opens.
    const words = [DRAFTS_KEY, SENDS_KEY].some((key) => !['{}', '[]', null].includes(session.getItem(key)));
    if (before !== null || !words) return before;
    forgetView(session, local);
    return '';
  } catch {
    forgetView(session, local);
    try {
      session.setItem(OWNER_KEY, principal);
      return before;
    } catch {
      return null;
    }
  }
}

/**
 * Instructions sent and never answered carry their text. They protect their own account from
 * sending twice (E04.06), so a login that only ran out keeps them: they go on a logout, or when
 * another account (`keep`) signs in.
 */
export function forgetUnansweredOf(local: KeyStore, principal: string | null): void {
  if (principal !== null) local.removeItem(`${UNANSWERED}${principal}`);
}

export function forgetUnanswered(local: KeyStore, keep?: string): void {
  const gone: string[] = [];
  for (let i = 0; i < local.length; i++) {
    const key = local.key(i);
    if (key?.startsWith(UNANSWERED) && key !== `${UNANSWERED}${keep}`) gone.push(key);
  }
  for (const key of gone) local.removeItem(key);
}
