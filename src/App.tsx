import { Suspense, lazy, useCallback, useEffect, useState, useRef, type FormEvent } from 'react';
import {
  api,
  ApiError,
  backendStatusFrom,
  authAfterFailedCheck,
  type AgentProfileInfo,
  type BackendStatus,
  type MeInfo,
  type ServerSession,
  type WorkspaceInfo,
} from './lib/api';
import { endIdentity, onIdentityLost, showIdentity, shownIdentity } from './lib/api';
import { attemptLogout, authChannel, clearLogoutPending, endsMark, forgetHeldMark, markLogoutPending, pendingLogout, type LogoutOutcome } from './lib/authSession';
import { UI_STATE_KEY, forgetUnanswered, forgetUnansweredOf, forgetView, tabAccount } from './lib/forgetAccount';
import { dropSentDraft, loadDrafts, saveDrafts, forgetSend, loadSends, rememberSend } from './lib/conversation';
import { RequestIds, answerLost, outcomeUnknown, provenNothingRan, browserStore, commandErrorText, type Unanswered } from './lib/requestIds';
import type { ControlState } from './lib/controls';
import type { DockHandlers } from './components/ControlDock';
import { answerable, toAttentionRequest } from './lib/serverAttention';
import { UnansweredRequests } from './components/UnansweredRequests';
import { asStale, isRunning, toAgentSession } from './lib/runtimeSessions';
import { commandUnderWay } from './lib/controls';
import { rejectStillMeant, stopStillMeant } from './lib/decisionGuard';
import { answerOrder, detailSignature, keepNewer, mergeSession, orderedSessions } from './lib/workspaceStream';
import { useWorkspaceStream } from './lib/useWorkspaceStream';
import { sessionBadge } from './lib/sessionBadge';
import { useAttentionNotifications } from './lib/useAttentionNotifications';
import { NotificationSettings } from './components/NotificationSettings';
import { forgetLiveStreams, forgetLiveStreamsOf, useAttemptStream } from './lib/useAttemptStream';
import { LoadBoundary } from './components/LoadBoundary';
import { forgetReadingPlaces, loadTerminalPrefs, saveTerminalPrefs, type TerminalPrefs } from './lib/terminal';
import { NewSessionPanel } from './components/NewSessionPanel';
import { QuotaReleaseDialog } from './components/QuotaReleaseDialog';
import {
  AgentSession,
  AttentionRequest,
  BlockedResolutionAction,
  FloorId,
  InspectorTab,
  RoomId,
  SessionDraftState,
  TopSection,
  WorkItem,
  WorkspaceDataset,
  WorkspaceTab,
} from './types/agentHq';
import { UnifiedHUD, OrgSubTab } from './components/UnifiedHUD';
import { OfficeFloorplan } from './components/OfficeFloorplan';
import { InspectorPanel } from './components/InspectorPanel';
import { SecondaryViews } from './components/SecondaryViews';
import { CommunicationWorkspace } from './components/CommunicationWorkspace';
import { MultiAgentWorkspace } from './components/MultiAgentWorkspace';
import {
  EMPTY_LAYOUT, activate, add, drop, loadLayout, saveLayout, setMode, shownSlots, streamTarget, type Layout,
} from './lib/multiLayout';
import { getPrimaryAttention } from './lib/attention';
import {
  accountFromPrincipal,
  applyPermissionDecision,
  applyResolveBlockedRequest,
  applyUserInputReply,
  applyWorkReviewDecision,
  createEmptyDataset,
  markRequestProcessing,
} from './lib/workspace';


/** Where the user was: ids and view settings only, never text they typed. */
interface UiState {
  tab?: WorkspaceTab;
  sessionId?: string;
  floor?: FloorId;
  room?: RoomId;
}

function readUiState(): UiState {
  try {
    const raw = window.sessionStorage.getItem(UI_STATE_KEY);
    return raw ? (JSON.parse(raw) as UiState) : {};
  } catch {
    return {};
  }
}

// Loaded when the Terminal view is first opened: the other views do not carry xterm.
const TerminalWorkspace = lazy(() => import('./components/TerminalWorkspace'));

/** What is known about a logout of this browser. */
type LogoutState = 'idle' | 'sending' | 'unconfirmed' | Exclude<LogoutOutcome, 'confirmed' | 'superseded'>;

/** What the login page says about a logout that is not over. */
const LOGOUT_NOTICE: Record<Exclude<LogoutState, 'idle'>, string> = {
  sending: 'Sedang mengakhiri login di server…',
  unconfirmed:
    'Keluar belum terkonfirmasi server. Data sudah dihapus dari layar ini, tetapi login di server mungkin masih berlaku.',
  unreached:
    'Keluar belum terkonfirmasi: permintaan mungkin belum sampai ke server, jadi login di server mungkin masih berlaku. Data sudah dihapus dari layar ini.',
  held:
    'Keluar belum terkonfirmasi: server sudah menerima permintaan dan menolak login ini, tetapi belum tersimpan di database. Data sudah dihapus dari layar ini.',
  volatile:
    'Keluar belum terkonfirmasi: server menerima permintaan tetapi tidak bisa menyimpannya, jadi login ini bisa berlaku lagi bila server dinyalakan ulang. Data sudah dihapus dari layar ini.',
};

function LoginGate({
  initialError,
  logout,
  onRetryLogout,
  onSuccess,
}: {
  initialError: string | null;
  logout: LogoutState;
  onRetryLogout: () => void;
  onSuccess: () => Promise<void>;
}) {
  const [principal, setPrincipal] = useState('owner');
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(initialError);
  const [submitting, setSubmitting] = useState(false);

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    setSubmitting(true);
    setError(null);
    try {
      await api.login(principal.trim(), password, () => clearLogoutPending(window.localStorage));
      await onSuccess();
    } catch (err) {
      setError(
        err instanceof ApiError && err.status === 401
          ? 'Kredensial tidak valid.'
          : err instanceof Error
            ? err.message
            : 'Login gagal.',
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="h-screen w-screen flex items-center justify-center bg-hq-deep text-hq-platinum">
      <form
        onSubmit={handleSubmit}
        className="w-full max-w-sm space-y-3 border border-hq-gunmetal/60 bg-hq-deep p-6 rounded"
      >
        <div className="space-y-1">
          <h1 className="font-semibold">Agent HQ</h1>
          <p className="text-xs text-hq-platinum/70">Living Workspace — login</p>
        </div>
        {logout !== 'idle' && (
          <div
            role="alert"
            data-testid="logout-unconfirmed"
            className="space-y-2 border border-amber-400/60 rounded px-3 py-2 text-xs text-amber-200"
          >
            <p>{LOGOUT_NOTICE[logout]}</p>
            {logout !== 'sending' && (
              <button
                type="button"
                onClick={onRetryLogout}
                className="px-2 py-1 rounded border border-amber-400/60 font-semibold"
              >
                Coba keluar lagi
              </button>
            )}
          </div>
        )}
        <label className="block text-xs text-hq-platinum/80">
          Principal
          <input
            value={principal}
            onChange={(e) => setPrincipal(e.target.value)}
            autoComplete="username"
            className="mt-1 w-full bg-transparent border border-hq-gunmetal/70 rounded px-3 py-2 text-sm"
          />
        </label>
        <label className="block text-xs text-hq-platinum/80">
          Password
          <input
            type="password"
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            className="mt-1 w-full bg-transparent border border-hq-gunmetal/70 rounded px-3 py-2 text-sm"
          />
        </label>
        {error && <p className="text-xs text-red-300">{error}</p>}
        <button
          type="submit"
          disabled={submitting}
          className="w-full px-4 py-2 rounded border border-hq-gunmetal bg-hq-gold-primary/20 hover:bg-hq-gold-primary/30 text-sm font-semibold disabled:opacity-50"
        >
          {submitting ? 'Memproses…' : 'Login'}
        </button>
      </form>
    </div>
  );
}

/**
 * One login, one App. A logout or another account mounts a new one, so nothing of the earlier one
 * (state, timers, sockets, answers still on their way) is left to be shown or acted on.
 */
export default function Root() {
  const [login, setLogin] = useState(0);
  const [logout, setLogout] = useState<LogoutState>(() =>
    pendingLogout(window.localStorage) ? 'unconfirmed' : 'idle',
  );
  const tabs = useRef<ReturnType<typeof authChannel> | null>(null);
  /** The mounted App asks the server who is signed in. */
  const check = useRef<() => void>(() => {});

  const endView = useCallback(() => {
    endIdentity();
    forgetView(window.sessionStorage, window.localStorage);
    forgetLiveStreams();
    forgetReadingPlaces();
    setLogin((n) => n + 1);
  }, []);

  const sendLogout = useCallback(async () => {
    setLogout('sending');
    const outcome = await attemptLogout(window.localStorage, (principal) =>
      // Asked again when its turn comes: a sign-in may have replaced the login meanwhile.
      api.logout(principal, () => pendingLogout(window.localStorage) !== null),
    );
    // Somebody may have signed in while the answer was on its way: then there is nothing to say.
    const over = endsMark(outcome) || !pendingLogout(window.localStorage);
    setLogout(over ? 'idle' : (outcome as LogoutState));
    if (over) tabs.current?.post('logged-out');
    // The browser holds another login than the one that was to end: ask whose.
    if (outcome === 'superseded') check.current();
  }, []);

  const signOut = useCallback(
    (principal: string | null) => {
      markLogoutPending(window.localStorage, principal);
      // Logging out, unlike running out, also drops the instructions that were never answered.
      forgetUnansweredOf(window.localStorage, principal);
      tabs.current?.post('logout');
      endView();
      void sendLogout();
    },
    [endView, sendLogout],
  );

  const signedIn = useCallback(() => {
    // The login replaced the cookie, and the server ended the one before it.
    clearLogoutPending(window.localStorage);
    setLogout('idle');
    tabs.current?.post('login');
  }, []);

  useEffect(() => {
    tabs.current = authChannel((signal) => {
      if (signal === 'logout') {
        const mark = pendingLogout(window.localStorage);
        const mine = shownIdentity();
        // A tab that still showed another account signed out: not this one's concern.
        if (mark?.principal && mine && mark.principal !== mine) return;
        // Already settled: the server says who is signed in.
        if (!mark) return check.current();
        // The tab that signed out sends the request; this one only stops showing the account.
        setLogout('unconfirmed');
        endView();
        return;
      }
      // Somebody signed in, or the logout is confirmed. The tab that knows has removed the stored
      // mark itself; only what this page holds on its own goes here.
      forgetHeldMark();
      // A late signal must not take down the notice about a newer logout.
      setLogout(pendingLogout(window.localStorage) ? 'unconfirmed' : 'idle');
      check.current();
    });
    // A logout that an earlier page could not finish: tried once on the way in.
    if (pendingLogout(window.localStorage)) void sendLogout();
    return () => {
      tabs.current?.close();
      tabs.current = null;
    };
  }, [endView, sendLogout]);

  return (
    <App
      key={login}
      logout={logout}
      check={check}
      onRetryLogout={() => void sendLogout()}
      onSignOut={signOut}
      onSignedIn={signedIn}
      onEnded={endView}
    />
  );
}

function App({
  logout,
  check,
  onRetryLogout,
  onSignOut,
  onSignedIn,
  onEnded,
}: {
  logout: LogoutState;
  check: { current: () => void };
  onRetryLogout: () => void;
  onSignOut: (principal: string | null) => void;
  onSignedIn: () => void;
  onEnded: () => void;
}) {
  const [requestIds] = useState(() => new RequestIds());
  // AHQ-E02.1-R1: normal operation starts from an EMPTY dataset. Identity comes
  // from the authenticated principal; sessions/requests/work items stay empty
  // until native runtime state exists (E03). Seed data is test-only.
  const [dataset, setDataset] = useState<WorkspaceDataset>(() =>
    createEmptyDataset(accountFromPrincipal(''))
  );

  const [topSection, setTopSection] = useState<TopSection>('command-center');
  const [orgTab, setOrgTab] = useState<OrgSubTab>('overview');
  const [workspaceTab, setWorkspaceTab] = useState<WorkspaceTab>(() => readUiState().tab ?? 'office');
  const [splitView, setSplitView] = useState<boolean>(true);
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(true);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>('conversation');
  const [expandedPopout, setExpandedPopout] = useState<boolean>(false);
  // On a narrow screen the list would hide the conversation, so it starts closed there.
  const [commNavigatorOpen, setCommNavigatorOpen] = useState<boolean>(() => window.innerWidth >= 768);
  // Details of the Communication workspace, closed until asked for: the conversation gets the room.
  const [commDetailOpen, setCommDetailOpen] = useState<boolean>(false);

  const [selectedRoom, setSelectedRoom] = useState<RoomId>(() => readUiState().room ?? 'waiting');
  const [activeFloor, setActiveFloor] = useState<FloorId>(() => readUiState().floor ?? 'all');
  // Restored from sessionStorage after a reload; the session itself always comes from the server.
  const [activeSessionId, setActiveSessionId] = useState<string>(() => readUiState().sessionId ?? '');

  // Attention Center is closed by default and opens only by user interaction.
  const [attentionOpen, setAttentionOpen] = useState<boolean>(false);
  const [selectedRequestId, setSelectedRequestId] = useState<string | null>(null);
  const [scrollTrigger, setScrollTrigger] = useState<number>(0);

  // Multi-Agent workspace (E05.06): which session is in which panel, kept per account.
  const [layout, setLayout] = useState<Layout>(EMPTY_LAYOUT);
  const [layoutOwner, setLayoutOwner] = useState<string | null>(null);
  const [picking, setPicking] = useState<number | null>(null);
  // On a phone the Multi view keeps the account line short; the rest is one tap away.
  const [accountOpen, setAccountOpen] = useState<boolean>(false);
  const [offered, setOffered] = useState<AttentionRequest | null>(null);
  // E05 batch 5.3: font size and list of the Terminal view, kept per account.
  const [terminalPrefs, setTerminalPrefs] = useState<TerminalPrefs>(() => loadTerminalPrefs(window.localStorage, ''));

  // Per-session unsent drafts preserved across mode/layout/focus transitions without cross-session leakage
  const [sessionDrafts, setSessionDrafts] = useState<Record<string, SessionDraftState>>(() =>
    loadDrafts(window.sessionStorage),
  );
  useEffect(() => saveDrafts(window.sessionStorage, sessionDrafts), [sessionDrafts]);

  // E02: authenticated server-backed state (cookie session).
  const [authStatus, setAuthStatus] = useState<'loading' | 'authed' | 'anon' | 'error'>('loading');
  const [me, setMe] = useState<MeInfo | null>(null);
  const [workspaces, setWorkspaces] = useState<WorkspaceInfo[]>([]);
  const [agentProfile, setAgentProfile] = useState<AgentProfileInfo | null>(null);
  const [authError, setAuthError] = useState<string | null>(null);
  const [workspaceError, setWorkspaceError] = useState<string | null>(null);
  // Control Plane + database health; deliberately separate from agent sessions.
  const [backendStatus, setBackendStatus] = useState<BackendStatus>('unreachable');

  const [sessionDetails, setSessionDetails] = useState<Record<string, ServerSession>>({});
  const [composingNew, setComposingNew] = useState<boolean>(false);
  const [actionBusy, setActionBusy] = useState<boolean>(false);
  /** The new session being made for the form on screen. It holds that form only, no session's controls. */
  const [creating, setCreating] = useState<symbol | null>(null);
  useEffect(() => {
    if (!composingNew) setCreating(null);
  }, [composingNew]);
  const [actionError, setActionError] = useState<string | null>(null);
  // The same words, kept with the session they are about, for its conversation.
  const [sessionErrors, setSessionErrors] = useState<Record<string, string>>({});
  const tellSession = useCallback((sessionId: string, text: string | null) => {
    if (text) setActionError(text);
    setSessionErrors((prev) => {
      const next = { ...prev };
      if (text) next[sessionId] = text;
      else delete next[sessionId];
      return next;
    });
  }, []);

  /** The state of a session each detail was last asked for. */
  const fetched = useRef(new Map<string, string>());
  const [detailRetry, setDetailRetry] = useState(0);
  /** Kept sessions to ask about again since the stream said the whole anew, and what is on screen. */
  const recheck = useRef(new Set<string>());
  const shownNow = useRef<string[]>([]);
  /** Details that did not answer. Asked again by one timer, never by a chain per failure. */
  const failing = useRef(new Set<string>());
  const retryTimer = useRef<number | null>(null);
  /** Details can answer out of order; an older one must not replace a newer one. */
  const [detailOrder] = useState(answerOrder);
  const refreshDetail = useCallback(async (id: string) => {
    if (!id) return;
    const turn = detailOrder.ask(id);
    try {
      const detail = await api.session(id);
      failing.current.delete(id);
      if (!detailOrder.take(id, turn)) return;
      setSessionDetails((prev) => {
        const kept = keepNewer(prev[id], detail);
        return kept === prev[id] ? prev : { ...prev, [id]: kept };
      });
    } catch (err) {
      if (err instanceof ApiError && (err.status === 404 || err.status === 403)) {
        // An answer to an earlier question must not bring it back.
        detailOrder.take(id, turn);
        failing.current.delete(id);
        // It is not there (any more) or not the caller's: nothing to wait for.
        setActiveSessionId((open) => (open === id ? '' : open));
        // Its panel is emptied and nothing that was read before stays on the screen.
        setLayout((prev) => drop(prev, id));
        setSessionDetails(({ [id]: gone, ...rest }) => {
          forgetLiveStreamsOf((gone?.attempts ?? []).flatMap((a) => a.executor_session_id ?? []));
          return rest;
        });
        return;
      }
      // Keep what is known and ask again: the change that asked for it may not come twice.
      fetched.current.delete(id);
      failing.current.add(id);
      retryTimer.current ??= window.setTimeout(() => {
        retryTimer.current = null;
        setDetailRetry((n) => n + 1);
        // One that is on no panel and was to be looked at again: whether it may still be read is
        // not known yet. Those on a panel are asked by the screen itself.
        for (const again of [...recheck.current]) {
          if (!failing.current.has(again)) recheck.current.delete(again);
          else if (!shownNow.current.includes(again)) void refreshDetail(again);
        }
      }, 3_000);
    }
  }, []);

  // Requests without an answer, also from before a reload (E0403-R2). The server is asked what
  // became of them; nothing is sent again without the user.
  const [unanswered, setUnanswered] = useState<Unanswered[]>([]);
  /** An instruction, remembered by this tab until the server has answered about it. */
  const sendInstruction = async (parts: unknown[], after?: string) => {
    const [, sessionId, prompt] = parts as [string, string, string];
    let sent = '';
    // This tab sent these words and has no answer: the same request, even when the shared list was
    // cleared by another tab and this page was reloaded.
    const prior = loadSends(window.sessionStorage).find((s) => s.sessionId === sessionId && s.prompt === prompt);
    if (prior) requestIds.adopt(parts, prior.id, prior.after);
    try {
      const updated = await requestIds.run(
        parts,
        (id, kept) => {
          sent = id;
          rememberSend(window.sessionStorage, { id, sessionId, prompt, after: kept ?? undefined });
          return api.sendMessage(sessionId, prompt, id, kept);
        },
        false,
        after,
      );
      forgetSend(window.sessionStorage, sent);
      return updated;
    } catch (err) {
      // A code that says nothing ran settles it too, whatever its status: the words stay a draft.
      if (!answerLost(err) || provenNothingRan(err)) forgetSend(window.sessionStorage, sent);
      throw err;
    }
  };

  /** The request for a new session that the form has no answer for, and where the user was. */
  const pendingCreate = useRef<{ id: string; form: number; moves: number } | null>(null);
  /** Counts what the user opened: another view, another form, another session. */
  const moves = useRef(0);
  const formNo = useRef(0);
  const settleCreate = useCallback((sessionId: string, requestId: string) => {
    // Only the answer to the request the form is waiting for.
    const asked = pendingCreate.current;
    if (!asked || asked.id !== requestId) return;
    pendingCreate.current = null;
    setActionError(null);
    // The form that was sent is closed, never a later one with other words in it.
    if (asked.form === formNo.current) setComposingNew(false);
    // And the user is taken there only if they have not gone anywhere meanwhile.
    if (asked.moves === moves.current) {
      setActiveSessionId(sessionId);
      setWorkspaceTab('communication');
    }
  }, []);

  const findUnanswered = useCallback(async () => {
    for (const r of requestIds.unanswered()) {
      if (r.parts[0] === 'stop') continue; // stopping again is safe
      try {
        const known = await api.findRequest(r.id);
        if (known.found) {
          // In one step with forgetting the id: no moment in which the form could make it again.
          if (known.session_id) settleCreate(known.session_id, r.id);
          requestIds.forget(r.id);
          if (r.parts[0] === 'message') {
            const [, sessionId, prompt] = r.parts as [string, string, string];
            setSessionDrafts((prev) => dropSentDraft(prev, sessionId, prompt));
            // It arrived after all, so what was said about it no longer holds.
            tellSession(sessionId, null);
            setActionError(null);
          }
        }
      } catch {
        /* cannot ask: it stays */
      }
    }
    // This tab's own instructions, also when another tab has already cleared the shared list: a
    // draft that the server has must not stay in the box to be sent a second time.
    for (const sent of loadSends(window.sessionStorage)) {
      try {
        if (!(await api.findRequest(sent.id)).found) continue;
        forgetSend(window.sessionStorage, sent.id);
        requestIds.forget(sent.id);
        setSessionDrafts((prev) => dropSentDraft(prev, sent.sessionId, sent.prompt));
        tellSession(sent.sessionId, null);
        setActionError(null);
      } catch {
        /* cannot ask: it stays */
      }
    }
    // The same for the form of a new session: it was made, so it is opened instead of made again.
    if (pendingCreate.current) {
      try {
        const asked = pendingCreate.current.id;
        const made = await api.findRequest(asked);
        if (made.found && made.session_id) settleCreate(made.session_id, asked);
      } catch {
        /* cannot ask: it stays */
      }
    }
    setUnanswered(requestIds.unanswered().filter((r) => r.parts[0] !== 'stop'));
  }, [tellSession, settleCreate]);
  const principal = me?.principal;
  // Only for another account: taking the list up again would drop what only this page still knows.
  useEffect(() => {
    if (authStatus === 'authed' && principal) requestIds.use(browserStore(principal));
  }, [authStatus, principal]);
  useEffect(() => {
    if (authStatus === 'authed' && principal) void findUnanswered();
  }, [authStatus, principal, backendStatus, findUnanswered]);

  // The layout of this account only; nothing is read or written while nobody is signed in.
  useEffect(() => {
    const owner = authStatus === 'authed' ? (principal ?? null) : null;
    setLayout(owner ? loadLayout(window.localStorage, owner) : EMPTY_LAYOUT);
    setLayoutOwner(owner);
  }, [authStatus, principal]);
  useEffect(() => {
    if (layoutOwner) saveLayout(window.localStorage, layoutOwner, layout);
  }, [layoutOwner, layout]);
  useEffect(() => {
    setTerminalPrefs(loadTerminalPrefs(window.localStorage, layoutOwner ?? ''));
  }, [layoutOwner]);
  const changeTerminalPrefs = (next: TerminalPrefs) => {
    setTerminalPrefs(next);
    if (layoutOwner) saveTerminalPrefs(window.localStorage, layoutOwner, next);
  };

  // One state for every mode (E05.02): sessions, what asks for a human and the counts, pushed by
  // the server. It is never seeded and never made up here.
  const refreshSessionRef = useRef<() => void>(() => {});
  const saidAnew = useRef<(listed: Set<string>) => void>(() => {});
  /** How often the server said the whole again: what may be seen can have changed. */
  const [accessAnew, setAccessAnew] = useState(0);
  const { workspace, loadMore } = useWorkspaceStream(
    authStatus === 'authed' ? (me?.principal ?? null) : null,
    () =>
      refreshSessionRef.current(),
    (listed) => saidAnew.current(listed),
  );
  // E05.5.1.1: told anew, possibly because access to something ended. What is kept from before and
  // not listed now is asked again (a refusal takes it off the screen), and so are the workspaces.
  saidAnew.current = (listed) => {
    setAccessAnew((n) => n + 1);
    for (const id of Object.keys(sessionDetails)) {
      if (listed.has(id)) continue;
      recheck.current.add(id);
      void refreshDetail(id);
    }
    void api.workspaces().then((ws) => setWorkspaces(ws.workspaces), () => {});
  };
  const attention = workspace.attention;
  const summaries = orderedSessions(workspace);
  const sessionList = [
    ...summaries.map((s) => mergeSession(s, sessionDetails[s.id])),
    // Just answered by a request, or older than what was loaded: not in the stream (yet).
    ...Object.values(sessionDetails).filter((d) => !workspace.sessions[d.id]),
  ];
  const activeDetail = sessionList.find((s) => s.id === activeSessionId);
  /** The attempt of a session that is still going, if there is one. */
  const executorOf = (id: string) => {
    const attempts = sessionList.find((s) => s.id === id)?.attempts ?? [];
    const last = attempts[attempts.length - 1];
    return last && !last.terminal ? last.executor_session_id : null;
  };
  // There is one live stream. In the Multi-Agent workspace it belongs to the active panel if that
  // session runs, else to the first panel that does.
  const onPanels = workspaceTab === 'multi-agent' && topSection !== 'organization';
  // An attempt nobody can prove any more (state unknown) is not one that says anything.
  const speaks = (id: string) => ['running', 'starting'].includes(sessionList.find((s) => s.id === id)?.status ?? '') && Boolean(executorOf(id));
  // The Terminal view has its own source and shows nothing of the execution stream.
  const onTerminal = workspaceTab === 'terminal' && topSection !== 'organization';
  const streamSessionId = onPanels ? (streamTarget(layout, speaks) ?? '') : onTerminal ? '' : activeSessionId;
  const streamExecutorId = streamSessionId ? executorOf(streamSessionId) : null;
  const liveStream = useAttemptStream(streamExecutorId, () => {
    void refreshDetail(streamSessionId);
  });

  // What was said about a lost answer goes once the session shows what happened.
  useEffect(() => {
    for (const [sid, text] of Object.entries(sessionErrors)) {
      const shown = sessionDetails[sid];
      if (!shown || !text.startsWith('Jawaban server tidak diterima')) continue;
      const settled = text.includes('keputusan')
        ? !shown.pending_permissions?.length
        : !isRunning(shown) && shown.status !== 'queued';
      if (settled) {
        tellSession(sid, null);
        setActionError(null);
      }
    }
  }, [sessionDetails, sessionErrors, tellSession]);

  const signedInAs = useRef<string | null>(null);
  const checking = useRef(false);
  const askedAgain = useRef(false);
  /** This view has been let go of: it asks nothing more. */
  const left = useRef(false);
  const checkedAt = useRef(0);
  const loadedAccount = useRef(false);
  const refreshSession = async () => {
    // While a logout is not confirmed, the cookie must not sign this browser in again.
    if (left.current) return;
    const leave = () => {
      left.current = true;
      onEnded();
    };
    // The browser holds another account's login now. Which view was open says nothing about an
    // account: it stays. What was in it does not.
    const leaveForAnother = () => {
      const { tab } = readUiState();
      leave();
      try {
        if (tab) window.sessionStorage.setItem(UI_STATE_KEY, JSON.stringify({ tab } satisfies UiState));
      } catch {
        /* the default view is opened */
      }
    };
    const pending = pendingLogout(window.localStorage);
    // A mark of another account than the one this tab shows is not about this login.
    if (pending && !(signedInAs.current && pending.principal && pending.principal !== signedInAs.current)) {
      if (signedInAs.current) leave();
      else setAuthStatus('anon');
      return;
    }
    if (checking.current) {
      // Not dropped: what it was asked for may have happened after the one under way asked.
      askedAgain.current = true;
      return;
    }
    checking.current = true;
    try {
      const meInfo = await api.me();
      // Another account than this tab showed, also before a reload or a login that ran out:
      // start over, so that nothing of the earlier one stays.
      const { tab } = readUiState();
      const kept = tabAccount(window.sessionStorage, window.localStorage, meInfo.principal);
      const before = signedInAs.current ?? kept;
      if (before !== null && before !== meInfo.principal) {
        // `tab` was read before: a full storage empties the view while it says whose it was.
        leaveForAnother();
        try {
          if (tab) window.sessionStorage.setItem(UI_STATE_KEY, JSON.stringify({ tab } satisfies UiState));
        } catch {
          /* the default view is opened */
        }
        return;
      }
      signedInAs.current = meInfo.principal;
      showIdentity(meInfo.principal);
      checkedAt.current = Date.now();
      forgetUnanswered(window.localStorage, meInfo.principal);
      setMe(meInfo);
      setDataset((prev) => ({ ...prev, account: accountFromPrincipal(meInfo.principal) }));
      setAuthStatus('authed');
      setAuthError(null);
      void loadAccount();
    } catch (err) {
      const status = err instanceof ApiError ? err.status : null;
      const code = err instanceof ApiError ? err.code : undefined;
      if (code === 'STALE_IDENTITY') return;
      if (code === 'IDENTITY_CHANGED') return leaveForAnother();
      // The server saw a logout that this browser has no mark of: finish it.
      if (code === 'LOGOUT_UNCONFIRMED') {
        // The answer may be late, about a login that a newer one has replaced: asked once more,
        // and no sign-in comes between that answer and what is done about it.
        const ended = await api.ifStillEnded(() => {
          left.current = true;
          onSignOut(signedInAs.current);
        });
        if (!ended) askedAgain.current = true;
        return;
      }
      const over = authAfterFailedCheck('loading', status, code) === 'anon';
      // The login ended: what it showed must not be there for whoever signs in next.
      if (over && signedInAs.current) return leave();
      if (over) {
        forgetView(window.sessionStorage, window.localStorage);
        setMe(null);
      }
      setAuthStatus((previous) => authAfterFailedCheck(previous, status, code));
      setAuthError(
        over ? null : err instanceof Error ? err.message : 'Backend tidak terjangkau.',
      );
    } finally {
      checking.current = false;
      if (askedAgain.current) {
        askedAgain.current = false;
        check.current();
      }
    }
  };

  /** Read once: a look at who is signed in costs one request. */
  const loadAccount = async () => {
    if (loadedAccount.current) return;
    loadedAccount.current = true;
    const [ws, prof] = await Promise.all([
      api.workspaces().catch(() => null),
      api.agentProfile().catch(() => null),
    ]);
    setWorkspaces(ws?.workspaces ?? []);
    setAgentProfile(prof);
    loadedAccount.current = Boolean(ws && prof);
  };

  const signInAgain = async () => {
    onSignedIn();
    // A signal may have let go of this view during the sign-in: then the new one asks.
    if (left.current) check.current();
    else await refreshSession();
  };
  check.current = () => void refreshSession();

  // Any request that finds the login gone, and a tab that is looked at again, ask who is there.
  useEffect(() => {
    onIdentityLost(() => check.current());
    const back = () => {
      if (document.hidden || !signedInAs.current) return;
      if (Date.now() - checkedAt.current > 5_000) check.current();
    };
    document.addEventListener('visibilitychange', back);
    window.addEventListener('focus', back);
    return () => {
      onIdentityLost(null);
      document.removeEventListener('visibilitychange', back);
      window.removeEventListener('focus', back);
    };
  }, [check]);

  refreshSessionRef.current = () => void refreshSession();

  useEffect(() => {
    void refreshSession();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => {
    if (authStatus !== 'authed') return;
    let cancelled = false;
    const poll = async () => {
      let next: BackendStatus;
      try {
        next = backendStatusFrom(await api.health());
      } catch {
        next = 'unreachable';
      }
      if (!cancelled) setBackendStatus(next);
    };
    void poll();
    const timer = window.setInterval(() => {
      void poll();
    }, 15000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
    // A stream that comes back (or goes) is a reason to ask again at once.
  }, [authStatus, workspace.link]);

  useEffect(() => {
    if (authStatus !== 'authed') return;
    if (!activeSessionId && summaries.length > 0) setActiveSessionId(summaries[0].id);
  }, [authStatus, activeSessionId, summaries]);

  const place = useRef<{ view: string; session: string; composing: boolean } | null>(null);
  useEffect(() => {
    const view = `${topSection}|${workspaceTab}|${composingNew}`;
    const before = place.current;
    // The first session being picked for an empty screen is not the user going somewhere.
    if (before && (before.view !== view || (before.session !== '' && before.session !== activeSessionId))) moves.current += 1;
    place.current = { view, session: activeSessionId, composing: composingNew };
  }, [topSection, workspaceTab, composingNew, activeSessionId]);

  // Transcripts are fetched only for the sessions on screen, and again only when their summary
  // shows that something changed.
  const onScreen = [
    activeSessionId,
    ...(workspaceTab === 'multi-agent' ? shownSlots(layout).map((i) => layout.slots[i] ?? '') : []),
  ].filter((id, i, all) => id && all.indexOf(id) === i);
  shownNow.current = onScreen;
  const wanted = onScreen
    .map((id) => `${id}=${workspace.sessions[id] ? detailSignature(workspace.sessions[id]) : ''}`)
    .join('\n');
  useEffect(() => {
    if (authStatus !== 'authed') {
      fetched.current.clear();
      return;
    }
    for (const line of wanted.split('\n')) {
      if (!line) continue;
      const cut = line.indexOf('=');
      const id = line.slice(0, cut);
      const signature = line.slice(cut + 1);
      if (fetched.current.get(id) === signature) continue;
      fetched.current.set(id, signature);
      void refreshDetail(id);
    }
  }, [authStatus, wanted, detailRetry, refreshDetail]);

  // A command still without a result is read again until it has one: its end may move nothing else.
  const unsettled = onScreen.filter((id) => commandUnderWay(sessionDetails[id])).join(',');
  useEffect(() => {
    if (!unsettled) return;
    const timer = window.setInterval(() => unsettled.split(',').forEach((id) => !failing.current.has(id) && void refreshDetail(id)), 3_000);
    return () => window.clearInterval(timer);
  }, [unsettled, refreshDetail]);

  // What a running session uses is measured, not announced: looked at now and then.
  const watched = streamSessionId || activeSessionId;
  const watchedDetail = sessionList.find((s) => s.id === watched);
  const watchedRunning = Boolean(watchedDetail && isRunning(watchedDetail));
  useEffect(() => {
    if (authStatus !== 'authed' || !watchedRunning) return;
    const timer = window.setInterval(() => void (failing.current.has(watched) ? undefined : refreshDetail(watched)), 10_000);
    return () => window.clearInterval(timer);
  }, [authStatus, watchedRunning, watched, refreshDetail]);

  useEffect(() => {
    try {
      window.sessionStorage.setItem(
        UI_STATE_KEY,
        JSON.stringify({
          tab: workspaceTab,
          sessionId: activeSessionId,
          floor: activeFloor,
          room: selectedRoom,
        } satisfies UiState),
      );
    } catch {
      /* storage unavailable: navigation state simply is not restored */
    }
  }, [workspaceTab, activeSessionId, activeFloor, selectedRoom]);

  const handleCreateSession = async (prompt: string, task?: { scope?: string; acceptance?: string }) => {
    if (!me?.workspace_id) {
      setActionError('Pilih workspace terdaftar dulu.');
      return;
    }
    // A new session sends an instruction. ('connecting' is only the first moment of a page.)
    if (workspace.link === 'stale') {
      setActionError('Data lama: sesi baru dapat dibuat setelah tersambung lagi.');
      return;
    }
    const mine = Symbol();
    setCreating(mine);
    setActionError(null);
    let asked = '';
    try {
      const workspaceId = me.workspace_id;
      const created = await requestIds.run(['create', workspaceId, prompt, task ?? null], (id) => {
        asked = id;
        pendingCreate.current = { id, form: formNo.current, moves: moves.current };
        return api.createSession(workspaceId, prompt, id, task);
      });
      setSessionDetails((prev) => ({ ...prev, [created.id]: keepNewer(prev[created.id], created) }));
      settleCreate(created.id, asked);
    } catch (err) {
      // Only its own: a later form may be waiting for another answer.
      if (!answerLost(err) && pendingCreate.current?.id === asked) pendingCreate.current = null;
      setActionError(commandErrorText(err, 'Gagal memulai sesi.'));
      // The button stays busy until it is known whether the session exists.
      await findUnanswered();
    } finally {
      // A later form that is waiting keeps its own.
      setCreating((held) => (held === mine ? null : held));
    }
  };

  /** E05.07: one command at a time per session; a second click while it is under way does nothing. */
  const underWay = useRef(new Set<string>());
  const [dockBusy, setDockBusy] = useState<Record<string, string>>({});
  const runFor = async (sessionId: string, what: string, task: () => Promise<void>): Promise<void> => {
    if (underWay.current.has(sessionId)) return;
    underWay.current.add(sessionId);
    setDockBusy((prev) => ({ ...prev, [sessionId]: what }));
    setActionError(null);
    tellSession(sessionId, null);
    try {
      await task();
    } finally {
      underWay.current.delete(sessionId);
      setDockBusy(({ [sessionId]: _done, ...rest }) => rest);
    }
  };

  const oldData = workspace.link !== 'live';
  /**
   * On old data nothing is sent on the browser's word: the server is asked first, which checks the
   * account and shows what the target is now. No answer, or another target: nothing is sent.
   */
  const confirmedNow = async (sessionId: string, meant: (fresh: ServerSession) => boolean) => {
    let fresh: ServerSession;
    try {
      fresh = await api.session(sessionId);
    } catch {
      tellSession(sessionId, 'Server belum dapat memeriksa sasarannya; perintah tidak dikirim.');
      return null;
    }
    setSessionDetails((prev) => ({ ...prev, [sessionId]: keepNewer(prev[sessionId], fresh) }));
    if (!meant(fresh)) {
      tellSession(sessionId, 'Sasaran perintah sudah berubah; perintah tidak dikirim.');
      return null;
    }
    return fresh;
  };

  // `attemptId` is the attempt on the screen: the server refuses the command for any other one.
  const handleStopSession = (sessionId: string, attemptId: string | null, queued: boolean, again = false) =>
    void runFor(sessionId, 'stop', async () => {
      if (oldData) {
        if (queued) return tellSession(sessionId, 'Data lama: antrean dapat dibatalkan setelah tersambung lagi.');
        if (!(await confirmedNow(sessionId, (fresh) => stopStillMeant(fresh, attemptId)))) return;
      }
      try {
        // Repeating a stop that was not proven is a new command (E04.06): a kept id would only
        // bring back the old result and ask nothing of the Executor.
        const updated = again
          ? await api.cancelSession(sessionId, crypto.randomUUID(), attemptId)
          : await requestIds.run(
              ['stop', sessionId, attemptId],
              (id) => api.cancelSession(sessionId, id, attemptId),
              true,
            );
        setSessionDetails((prev) => ({ ...prev, [sessionId]: keepNewer(prev[sessionId], updated) }));
      } catch (err) {
        tellSession(
          sessionId,
          outcomeUnknown(err)
            ? queued
              ? 'Jawaban server tidak diterima. Belum diketahui apakah antrean sudah dibatalkan; lihat status terbaru sebelum mengulang.'
              : 'Jawaban server tidak diterima. Belum diketahui apakah penghentian sudah diterima; lihat status terbaru sebelum mengulang.'
            : commandErrorText(err, 'Gagal menghentikan sesi.'),
        );
        void refreshDetail(sessionId);
      }
    });

  const handleReplyPermission = (sessionId: string, requestId: string, decision: 'once' | 'reject') =>
    void runFor(sessionId, `reply:${requestId}`, async () => {
      try {
        // A decision is for the request on the screen and its attempt, or it is not sent.
        let request = sessionList.find((s) => s.id === sessionId)?.pending_permissions?.find((p) => p.id === requestId);
        if (oldData) {
          if (decision === 'once') return tellSession(sessionId, 'Data lama: izin baru dapat diberikan setelah tersambung lagi.');
          const fresh = await confirmedNow(sessionId, (f) => Boolean(rejectStillMeant(f, requestId)));
          if (!fresh) return;
          request = rejectStillMeant(fresh, requestId);
        }
        if (!request) {
          tellSession(sessionId, 'Permintaan izin ini sudah tidak berlaku; keputusan tidak dikirim.');
          void refreshDetail(sessionId);
          return;
        }
        const updated = await api.replyPermission(sessionId, requestId, decision, request.attempt_id);
        setSessionDetails((prev) => ({ ...prev, [sessionId]: keepNewer(prev[sessionId], updated) }));
      } catch (err) {
        tellSession(
          sessionId,
          outcomeUnknown(err)
            ? 'Jawaban server tidak diterima. Belum diketahui apakah keputusan sudah sampai; lihat status terbaru.'
            : commandErrorText(err, 'Gagal mengirim keputusan izin.'),
        );
        void refreshDetail(sessionId);
      }
    });

  /** Ask again what is true. It sends no instruction. */
  const handleCheckSession = (sessionId: string, control: ControlState) =>
    void runFor(sessionId, 'check', async () => {
      try {
        if (control.check === 'runtime' && control.attemptId && control.phase) {
          await api.recover(sessionId, 'check_again', control.attemptId, control.phase);
        }
      } catch (err) {
        tellSession(sessionId, commandErrorText(err, 'Keadaan belum dapat diperiksa.'));
      }
      await refreshDetail(sessionId);
    });

  // An instruction under way, per session: it stays known when its panel or view is closed.
  const sendingFor = useRef(new Map<string, Promise<boolean>>());
  const [sending, setSending] = useState<Record<string, boolean>>({});

  const dockFor = (sessionId: string | undefined): DockHandlers => ({
    busy: (sessionId ? (dockBusy[sessionId] ?? (sending[sessionId] ? 'send' : undefined)) : undefined) ?? (actionBusy ? 'other' : null),
    onStop: handleStopSession,
    onCheck: handleCheckSession,
    onReply: handleReplyPermission,
    onAttention: (id, action) => void actOnAttention(id, action),
  });

  const handleSelectWorkspace = async (workspaceId: string) => {
    try {
      await api.selectWorkspace(workspaceId);
      setMe((prev) => (prev ? { ...prev, workspace_id: workspaceId } : prev));
      setWorkspaceError(null);
    } catch (err) {
      setWorkspaceError(
        err instanceof Error ? err.message : 'Gagal memilih workspace.',
      );
    }
  };

  const retryUnanswered = async (r: Unanswered) => {
    setActionBusy(true);
    setActionError(null);
    try {
      const [kind, target, prompt, task] = r.parts as [string, string, string, { scope?: string; acceptance?: string } | null];
      const movesBefore = moves.current;
      const done =
        kind === 'create'
          ? await requestIds.run(r.parts, (id) => api.createSession(target, prompt, id, task ?? undefined))
          : await sendInstruction(r.parts, r.after);
      setSessionDetails((prev) => ({ ...prev, [done.id]: keepNewer(prev[done.id], done) }));
      if (kind !== 'create') setSessionDrafts((prev) => dropSentDraft(prev, target, prompt));
      if (pendingCreate.current?.id === r.id) settleCreate(done.id, r.id);
      // Not away from what the user has opened meanwhile.
      else if (moves.current === movesBefore) setActiveSessionId(done.id);
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal mengirim ulang.'));
    } finally {
      setActionBusy(false);
      void findUnanswered();
    }
  };

  const discardUnanswered = (r: Unanswered) => {
    requestIds.forget(r.id);
    // Given up: these words are a new request from now on.
    forgetSend(window.sessionStorage, r.id);
    if (pendingCreate.current?.id === r.id) pendingCreate.current = null;
    void findUnanswered();
  };

  // Lifting a quota hold reaches past the session in view, so it is asked about first.
  const [releaseFor, setReleaseFor] = useState<string | null>(null);
  const actOnAttention = async (id: string, action: 'approve_once' | 'reject' | 'dismiss' | 'retry_now' | 'acknowledge') => {
    // Retrying sends the instruction again: not on old data.
    if (action === 'retry_now') return oldData ? undefined : setReleaseFor(id);
    const item = attention.find((i) => i.id === id);
    const sessionId = item?.session_id;
    // What is no longer asked is not answered.
    if (!sessionId) return;
    await runFor(sessionId, `reply:${id}`, async () => {
      if (oldData && action === 'approve_once') return;
      if (oldData && action === 'reject' && !(await confirmedNow(sessionId, (f) => Boolean(rejectStillMeant(f, item.native_request_id ?? ''))))) return;
      try {
        if (action === 'acknowledge') await api.acknowledgeAttention(id);
        else await api.respondAttention(id, action);
      } catch (err) {
        tellSession(sessionId, commandErrorText(err, 'Gagal menjawab permintaan.'));
      } finally {
        void refreshDetail(sessionId);
      }
    });
  };

  // Prevent duplicate concurrent submissions per request ID
  const inFlightDecisionsRef = useRef<Set<string>>(new Set());

  // Truthful surfaces: only real, server-recorded native sessions are shown. Seeded demo data
  // stays in `dataset` for internal handlers/tests and is never presented as activity.
  const uiSessions: AgentSession[] = sessionList.map((record) => {
    const session = toAgentSession(
      record,
      record.id === streamSessionId ? liveStream : null,
      dataset.account.username,
      agentProfile,
    );
    const stateBadge = sessionBadge(record, workspace.link);
    if (!session.runtime) return { ...session, stateBadge };
    const pendingPermissions = answerable(session.runtime.pendingPermissions, session.id, attention);
    const shown = { ...session, stateBadge, runtime: { ...session.runtime, pendingPermissions } };
    return stateBadge.label === 'DATA LAMA' ? asStale(shown) : shown;
  });
  const uiAttentionRequests: AttentionRequest[] = attention.map((i) => {
    const request = toAttentionRequest(
      i,
      sessionList.find((s) => s.id === i.session_id)?.workspace_name ?? '—',
      uiSessions.find((s) => s.id === i.session_id)?.agentName,
    );
    // Retrying and allowing are not offered on old data.
    return workspace.link === 'live' ? request : { ...request, actions: request.actions?.filter((a) => a !== 'retry_now' && a !== 'approve_once') };
  });
  const uiWorkItems: WorkItem[] = [];
  const openFromNotification = useRef<(id: string) => void>(() => {});
  const notifications = useAttentionNotifications(
    attention,
    workspace.link === 'live',
    (i) => sessionList.find((s) => s.id === i.session_id)?.workspace_name ?? '—',
    (i) => openFromNotification.current(i.id),
  );
  const chosen = uiSessions.find((s) => s.id === activeSessionId);
  const restoring = Boolean(activeSessionId) && !chosen;
  const activeSession = chosen ?? (restoring ? undefined : uiSessions[0]);

  const handleDraftChange = (sessionId: string, next: SessionDraftState) => {
    setSessionDrafts((prev) => ({
      ...prev,
      [sessionId]: next,
    }));
  };

  const handleSelectRoomAndSession = (roomId: RoomId, sessionId?: string) => {
    setTopSection('command-center');
    setWorkspaceTab('office');
    setSelectedRoom(roomId);
    if (activeFloor !== 'all') {
      setActiveFloor('all');
    }
    if (sessionId) {
      setActiveSessionId(sessionId);
    }
    setInspectorOpen(true);
    setSplitView(true);
  };

  const handleResetLayout = () => {
    setSelectedRoom('waiting');
    setActiveFloor('all');
    setWorkspaceTab('office');
    setSplitView(true);
    setInspectorOpen(true);
    setExpandedPopout(false);
    setInspectorTab('conversation');
    setSelectedRequestId(null);
    setOffered(null);
    setActiveSessionId(dataset.sessions[0]?.id ?? '');
  };

  const handleSelectAttentionRequest = (req: AttentionRequest) => {
    setAttentionOpen(false);
    setSelectedRequestId(req.id);
    setTopSection('command-center');

    if (workspaceTab === 'multi-agent') {
      const at = layout.slots.indexOf(req.sessionId);
      if (at >= 0 && shownSlots(layout).includes(at)) {
        setOffered(null);
        setLayout(activate(layout, at));
        setActiveSessionId(req.sessionId);
        setSelectedRoom(req.roomId);
        setScrollTrigger((n) => n + 1);
      } else {
        // Offered, so that no panel changes under the user's hands.
        setOffered(req);
      }
      return;
    }

    if (workspaceTab !== 'communication') {
      setWorkspaceTab('office');
    }
    setSelectedRoom(req.roomId);
    setActiveFloor('all');
    setActiveSessionId(req.sessionId);
    setInspectorOpen(true);
    setSplitView(true);
    setInspectorTab('conversation');
    setScrollTrigger((n) => n + 1);
  };

  openFromNotification.current = (id) => {
    const request = uiAttentionRequests.find((r) => r.id === id);
    if (request) handleSelectAttentionRequest(request);
  };

  const handleSelectWorkItem = (wi: WorkItem) => {
    const session = dataset.sessions.find((s) => s.id === wi.sessionId);
    setTopSection('command-center');
    if (workspaceTab === 'multi-agent') {
      setLayout((prev) => add(prev, wi.sessionId));
      if (session) {
        setSelectedRoom(session.roomId);
        setActiveSessionId(session.id);
      }
      setSelectedRequestId(wi.id);
      setScrollTrigger((n) => n + 1);
      return;
    }
    if (workspaceTab !== 'communication') {
      setWorkspaceTab('office');
    }
    if (session) {
      setSelectedRoom(session.roomId);
      setActiveSessionId(session.id);
    }
    setActiveFloor('all');
    setInspectorOpen(true);
    setSplitView(true);
    setSelectedRequestId(wi.id);
    const hasInlineCard = session?.timeline.some(
      (t) => t.kind === 'work_approval' && t.workItemId === wi.id
    );
    setInspectorTab(hasInlineCard ? 'conversation' : 'work');
    setScrollTrigger((n) => n + 1);
  };

  const openCommunication = (id: string) => {
    setActiveSessionId(id);
    setComposingNew(false);
    setActionError(null);
    if (window.innerWidth < 768) setCommNavigatorOpen(false);
    setWorkspaceTab('communication');
  };

  /** The terminal of this session: a change of view only, nothing is started. */
  const openTerminal = (id: string) => {
    setActiveSessionId(id);
    setComposingNew(false);
    setActionError(null);
    setWorkspaceTab('terminal');
  };

  /** The Office with the character of this session selected. */
  const openOffice = (id: string) => {
    const session = uiSessions.find((s) => s.id === id);
    setActiveSessionId(id);
    if (session) setSelectedRoom(session.roomId);
    setActiveFloor('all');
    setInspectorOpen(true);
    setSplitView(true);
    setWorkspaceTab('office');
  };

  const handlePermissionDecision = (requestId: string, decision: 'approved' | 'rejected') => {
    if (attention.some((i) => i.id === requestId)) {
      void actOnAttention(requestId, decision === 'approved' ? 'approve_once' : 'reject');
      return;
    }
    if (inFlightDecisionsRef.current.has(requestId)) return;

    const targetReq = dataset.attentionRequests.find((r) => r.id === requestId);
    if (!targetReq || (targetReq.status !== 'pending' && targetReq.status !== 'failed')) {
      return;
    }

    inFlightDecisionsRef.current.add(requestId);
    const nowTime = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });

    // Transition immediately to processing to prevent duplicate clicks
    setDataset((prev) => markRequestProcessing(prev, requestId));

    setTimeout(() => {
      inFlightDecisionsRef.current.delete(requestId);
      setDataset((prev) =>
        applyPermissionDecision(prev, requestId, decision, {
          username: prev.account.username,
          nowTime,
          nowMs: Date.now(),
        })
      );
    }, 240);
  };

  const handleUserInputReply = (requestId: string, replyText: string) => {
    const nowTime = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    setDataset((prev) =>
      applyUserInputReply(prev, requestId, replyText, {
        username: prev.account.username,
        nowTime,
        nowMs: Date.now(),
      })
    );
  };

  const handleResolveBlockedRequest = (
    requestId: string,
    action: BlockedResolutionAction
  ) => {
    if (attention.some((i) => i.id === requestId)) {
      if (action !== 'retry') void actOnAttention(requestId, action);
      return;
    }
    const nowTime = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    setDataset((prev) =>
      applyResolveBlockedRequest(prev, requestId, action, {
        username: prev.account.username,
        nowTime,
        nowMs: Date.now(),
      })
    );
  };

  const handleWorkReviewDecision = (
    workItemId: string,
    decision: 'approved' | 'rejected' | 'changes_requested',
    note?: string
  ) => {
    const nowTime = new Date().toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    setDataset((prev) =>
      applyWorkReviewDecision(prev, workItemId, decision, note, {
        username: prev.account.username,
        nowTime,
        nowMs: Date.now(),
      })
    );
  };

  /** true = the server took it, and only then the draft goes. */
  /** A second press for the same session waits for the first, from whichever panel or view. */
  const handleSendMessage = (sessionId: string, text: string): Promise<boolean> => {
    const under = sendingFor.current.get(sessionId);
    if (under) return under;
    const sent = sendNow(sessionId, text).finally(() => {
      sendingFor.current.delete(sessionId);
      setSending(({ [sessionId]: _done, ...rest }) => rest);
    });
    sendingFor.current.set(sessionId, sent);
    setSending((prev) => ({ ...prev, [sessionId]: true }));
    return sent;
  };

  const sendNow = async (sessionId: string, text: string): Promise<boolean> => {
    setActionError(null);
    tellSession(sessionId, null);
    try {
      // Bound to the latest instruction in the conversation on the screen (E05.07).
      const seen = sessionList.find((x) => x.id === sessionId);
      const updated = await sendInstruction(
        ['message', sessionId, text],
        seen?.attempts?.at(-1)?.attempt_id ?? seen?.attempt?.attempt_id,
      );
      setSessionDetails((prev) => ({ ...prev, [sessionId]: keepNewer(prev[sessionId], updated) }));
      // What was typed meanwhile is a new draft and stays.
      setSessionDrafts((prev) => dropSentDraft(prev, sessionId, text));
      return true;
    } catch (err) {
      tellSession(sessionId, commandErrorText(err, 'Gagal mengirim instruksi.'));
      void findUnanswered();
      void refreshDetail(sessionId);
      return false;
    }
  };

  if (authStatus === 'loading') {
    return (
      <div className="h-screen w-screen flex items-center justify-center bg-hq-deep text-hq-platinum">
        Memuat sesi…
      </div>
    );
  }
  if (authStatus !== 'authed') {
    return (
      <LoginGate
        initialError={authError}
        logout={logout}
        onRetryLogout={onRetryLogout}
        onSuccess={signInAgain}
      />
    );
  }

  const shortBar = workspaceTab === 'multi-agent' && topSection !== 'organization' && !accountOpen;
  const secondary = shortBar ? 'max-sm:hidden' : '';

  return (
    <div className="h-screen w-screen flex flex-col bg-hq-deep text-hq-platinum overflow-hidden selection:bg-hq-gold-primary/25 selection:text-[#FFE394]">
      <UnifiedHUD
        topSection={topSection}
        onChangeTopSection={setTopSection}
        orgTab={orgTab}
        onChangeOrgTab={setOrgTab}
        workspaceTab={workspaceTab}
        onChangeWorkspaceTab={(tab) => {
          setAttentionOpen(false);
          setOffered(null);
          setPicking(null);
          setWorkspaceTab(tab);
        }}
        terminalSidebar={terminalPrefs.sidebar}
        onToggleTerminalSidebar={() => changeTerminalPrefs({ ...terminalPrefs, sidebar: !terminalPrefs.sidebar })}
        account={dataset.account}
        backendStatus={backendStatus}
        sessions={uiSessions}
        activeSessionId={activeSessionId}
        onSelectSession={setActiveSessionId}
        attentionRequests={uiAttentionRequests}
        selectedRequestId={selectedRequestId}
        attentionOpen={attentionOpen}
        onToggleAttention={() => setAttentionOpen((o) => !o)}
        onCloseAttention={() => setAttentionOpen(false)}
        onSelectAttentionRequest={handleSelectAttentionRequest}
        onViewAllRequests={() => {
          setAttentionOpen(false);
          setTopSection('command-center');
          setWorkspaceTab('communication');
        }}
        onAttentionAction={(id, action) => void actOnAttention(id, action)}
        attentionBusy={actionBusy || Object.keys(dockBusy).length > 0}
        attentionFooter={
          <NotificationSettings settings={notifications.settings} onChange={notifications.change} />
        }
        counts={workspace.counts}
        link={workspace.link}
        workUnavailable
        workItems={uiWorkItems}
        onSelectWorkItem={handleSelectWorkItem}
        tasks={[]}
        onSelectRoomAndSession={handleSelectRoomAndSession}
        onResetLayout={handleResetLayout}
        splitView={splitView}
        onSetOfficeLayoutMode={(mode) => {
          const isSplit = mode === 'split';
          setSplitView(isSplit);
          setInspectorOpen(isSplit);
        }}
        inspectorOpen={workspaceTab === 'communication' ? commDetailOpen : inspectorOpen}
        onToggleInspector={() => {
          if (workspaceTab === 'communication') {
            setCommDetailOpen((open) => !open);
            return;
          }
          const next = !inspectorOpen;
          setInspectorOpen(next);
          setSplitView(next);
        }}
        expandedPopout={expandedPopout}
        onTogglePopout={() => setExpandedPopout((e) => !e)}
        commNavigatorOpen={commNavigatorOpen}
        onToggleCommNavigator={() => setCommNavigatorOpen((o) => !o)}
        onFocusConversationOnly={() => {
          setCommNavigatorOpen(false);
          setCommDetailOpen(false);
        }}
        multiAgentMode={layout.mode}
        onChangeMultiAgentMode={(mode) => setLayout((prev) => setMode(prev, mode))}
        onOpenAddSessionPicker={() =>
          setPicking(shownSlots(layout).find((i) => !layout.slots[i]) ?? layout.active)
        }
      />

      {me && (
        <div className="flex flex-wrap items-center gap-3 px-4 py-1.5 border-b border-hq-gunmetal/55 bg-hq-deep text-xs text-hq-platinum/85 shrink-0">
          <span className={secondary}>{me.principal}</span>
          <select
            aria-label="Workspace"
            className="bg-transparent border border-hq-gunmetal/70 rounded px-2 py-1"
            value={me.workspace_id ?? ''}
            onChange={(e) => {
              void handleSelectWorkspace(e.target.value);
            }}
          >
            <option value="" disabled>
              Pilih workspace
            </option>
            {workspaces.map((w) => (
              <option key={w.id} value={w.id}>
                {w.name}
              </option>
            ))}
          </select>
          <span className={secondary} title="Konfigurasi profil agen dari database. Ini bukan sesi agent yang berjalan.">
            {agentProfile
              ? `Profil agen: ${agentProfile.display_name} · revisi ${agentProfile.revision}`
              : 'Profil agen belum tersedia'}
          </span>
          <span className={secondary} title="Jumlah sesi native OpenCode yang tercatat di server (bukan jumlah proses aktif).">
            Sesi native: {workspace.counts?.total ?? uiSessions.length}
          </span>
          {workspace.next && (
            <button
              type="button"
              className={`px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20 ${secondary}`}
              onClick={() => void loadMore().catch(() => setActionError('Gagal memuat sesi lama.'))}
            >
              Muat sesi lebih lama ({uiSessions.length} tampil)
            </button>
          )}
          <button
            type="button"
            className={`px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20 ${secondary}`}
            onClick={() => {
              setActionError(null);
              setComposingNew(true);
              setTopSection('command-center');
              setWorkspaceTab('communication');
            }}
          >
            Sesi baru
          </button>
          {workspaceError && <span className="text-red-300">{workspaceError}</span>}
          {actionError &&
            !((workspaceTab === 'communication' || (workspaceTab === 'multi-agent' && shownSlots(layout).some((i) => sessionErrors[layout.slots[i] ?? ''] === actionError)) || (workspaceTab === 'office' && inspectorOpen)) && topSection !== 'organization' && (workspaceTab === 'multi-agent' || sessionErrors[activeSessionId] === actionError)) && (
            <span role="alert" className="text-red-300">
              {/* Beside other sessions, a message that is about one of them says which. */}
              {workspaceTab === 'multi-agent' &&
                uiSessions.find((x) => sessionErrors[x.id] === actionError)?.agentName?.concat(': ')}
              {actionError}
            </span>
          )}
          {workspaceTab === 'multi-agent' && topSection !== 'organization' && (
            <button
              type="button"
              aria-expanded={accountOpen}
              className="sm:hidden ml-auto px-2 py-1 rounded border border-hq-gunmetal/70"
              onClick={() => setAccountOpen((open) => !open)}
            >
              Akun &amp; detail
            </button>
          )}
          <button
            type="button"
            className={`ml-auto px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20 ${secondary}`}
            onClick={() => {
              onSignOut(me?.principal ?? null);
            }}
          >
            Logout
          </button>
        </div>
      )}

      <UnansweredRequests
        requests={unanswered}
        // Sending again is sending an instruction: not while the data is old.
        busy={actionBusy || creating !== null || oldData}
        nameOf={(id) => uiSessions.find((x) => x.id === id)?.agentName}
        onRetry={(r) => void retryUnanswered(r)}
        onDiscard={discardUnanswered}
      />

      {topSection === 'organization' ? (
        <SecondaryViews
          mode="organization"
          sessions={uiSessions}
          attentionRequests={uiAttentionRequests}
          onJumpToSession={handleSelectRoomAndSession}
          onSelectAttentionRequest={handleSelectAttentionRequest}
          currentUsername={dataset.account.username}
          activeOrgTab={orgTab}
          onChangeOrgTab={setOrgTab}
        />
      ) : workspaceTab === 'communication' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <CommunicationWorkspace
            sessions={uiSessions}
            activeSession={activeSession}
            currentUsername={dataset.account.username}
            attentionRequests={uiAttentionRequests}
            workItems={uiWorkItems}
            evidenceRecords={[]}
            tasks={[]}
            navigatorOpen={commNavigatorOpen}
            onToggleNavigator={() => setCommNavigatorOpen((o) => !o)}
            inspectorOpen={commDetailOpen}
            onToggleInspector={() => setCommDetailOpen((open) => !open)}
            highlightedRequestId={selectedRequestId}
            scrollTrigger={scrollTrigger}
            sendError={activeSession ? (sessionErrors[activeSession.id] ?? null) : null}
            onSelectSession={(sessionId) => {
              setActiveSessionId(sessionId);
              setComposingNew(false);
              if (window.innerWidth < 768) setCommNavigatorOpen(false);
              const firstUnresolvedForSession = getPrimaryAttention(
                dataset.attentionRequests,
                sessionId
              ).primary;
              setSelectedRequestId(firstUnresolvedForSession?.id ?? null);
            }}
            onFocusRequestInSession={(req) => {
              setSelectedRequestId(req.id);
              setScrollTrigger((n) => n + 1);
            }}
            draft={activeSession ? sessionDrafts[activeSession.id] : undefined}
            onDraftChange={handleDraftChange}
            onSendMessage={handleSendMessage}
            sending={Boolean(activeSession && sending[activeSession.id])}
            dock={dockFor(activeSession?.id)}
            loading={restoring}
            newSession={
              composingNew || (uiSessions.length === 0 && !restoring) ? (
                <NewSessionPanel
                  workspaceName={workspaces.find((w) => w.id === me?.workspace_id)?.name ?? null}
                  busy={actionBusy || creating !== null}
                  error={actionError}
                  onCreate={(prompt, task) => {
                    void handleCreateSession(prompt, task);
                  }}
                  onCancel={uiSessions.length > 0 ? () => setComposingNew(false) : undefined}
                  onEdit={() => {
                    formNo.current += 1;
                  }}
                />
              ) : undefined
            }
            onPermissionDecision={handlePermissionDecision}
            onUserInputReply={handleUserInputReply}
            onResolveBlockedRequest={handleResolveBlockedRequest}
            onWorkReviewDecision={handleWorkReviewDecision}
            onOpenTerminal={openTerminal}
          />
        </main>
      ) : workspaceTab === 'terminal' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <LoadBoundary what="Terminal">
          <Suspense fallback={<p className="m-auto text-[12.5px] text-hq-muted">Memuat Terminal…</p>}>
            <TerminalWorkspace
              sessions={uiSessions}
              records={sessionList}
              attentionRequests={uiAttentionRequests}
              activeSessionId={activeSession?.id ?? ''}
              onSelectSession={setActiveSessionId}
              prefs={terminalPrefs}
              onPrefs={changeTerminalPrefs}
              hasMore={Boolean(workspace.next)}
              onLoadMore={() => void loadMore().catch(() => setActionError('Gagal memuat sesi lama.'))}
              access={accessAnew}
            />
          </Suspense>
          </LoadBoundary>
        </main>
      ) : workspaceTab === 'multi-agent' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <MultiAgentWorkspace
            sessions={uiSessions}
            layout={layout}
            onLayout={setLayout}
            onSelect={setActiveSessionId}
            hasMore={Boolean(workspace.next)}
            onLoadMore={() => void loadMore().catch(() => setActionError('Gagal memuat sesi lama.'))}
            picking={picking}
            onPick={setPicking}
            offered={offered && uiAttentionRequests.some((r) => r.id === offered.id) ? offered : null}
            onDismissOffered={() => setOffered(null)}
            currentUsername={dataset.account.username}
            attentionRequests={uiAttentionRequests}
            highlightedRequestId={selectedRequestId}
            scrollTrigger={scrollTrigger}
            liveSessionId={streamExecutorId ? streamSessionId : null}
            linkUp={workspace.link === 'live'}
            drafts={sessionDrafts}
            onDraftChange={handleDraftChange}
            onSendMessage={handleSendMessage}
            sending={sending}
            sendError={(id) => sessionErrors[id] ?? null}
            dockFor={dockFor}
            onOpenComms={openCommunication}
            onOpenOffice={openOffice}
            onOpenTerminal={openTerminal}
            onPermissionDecision={handlePermissionDecision}
            onUserInputReply={handleUserInputReply}
            onResolveBlockedRequest={handleResolveBlockedRequest}
            onWorkReviewDecision={handleWorkReviewDecision}
          />
        </main>
      ) : (
        <main className="flex-1 min-h-0 flex flex-col md:flex-row overflow-hidden">
          <OfficeFloorplan
            selectedRoom={selectedRoom}
            onSelectRoom={setSelectedRoom}
            activeFloor={activeFloor}
            onChangeFloor={setActiveFloor}
            records={sessionList}
            profile={agentProfile}
            link={workspace.link}
            activeSessionId={activeSessionId}
            onSelectSession={(id) => {
              setActiveSessionId(id);
              setInspectorOpen(true);
              setSplitView(true);
            }}
            onOpenCommunication={openCommunication}
            onOpenAttention={(id) => openFromNotification.current(id)}
            workItems={uiWorkItems}
          />

          {inspectorOpen && activeSession && (
            <InspectorPanel
              onOpenTerminal={openTerminal}
              sending={Boolean(sending[activeSession.id])}
              session={activeSession}
              currentUsername={dataset.account.username}
              activeTab={inspectorTab}
              onChangeTab={setInspectorTab}
              attentionRequests={uiAttentionRequests}
              workItems={uiWorkItems}
              evidenceRecords={[]}
              highlightedRequestId={selectedRequestId}
              scrollTrigger={scrollTrigger}
              onClose={() => {
                setInspectorOpen(false);
                setSplitView(false);
              }}
              draft={activeSession ? sessionDrafts[activeSession.id] : undefined}
              onDraftChange={handleDraftChange}
              onSendMessage={handleSendMessage}
              onPermissionDecision={handlePermissionDecision}
              onUserInputReply={handleUserInputReply}
              onResolveBlockedRequest={handleResolveBlockedRequest}
              onWorkReviewDecision={handleWorkReviewDecision}
              expandedPopout={expandedPopout}
              dock={dockFor(activeSession?.id)}
              sendError={activeSession ? (sessionErrors[activeSession.id] ?? null) : null}
              onTogglePopout={() => setExpandedPopout((e) => !e)}
            />
          )}
        </main>
      )}
      {releaseFor && (
        <QuotaReleaseDialog
          requestId={releaseFor}
          old={oldData}
          onClose={() => setReleaseFor(null)}
          onDone={() => {
            const sessionId = attention.find((i) => i.id === releaseFor)?.session_id;
            if (sessionId) void refreshDetail(sessionId);
          }}
        />
      )}
    </div>
  );
}
