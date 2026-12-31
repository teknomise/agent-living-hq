import { useCallback, useEffect, useState, useRef, type FormEvent } from 'react';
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
import { UI_STATE_KEY, forgetUnanswered, forgetView } from './lib/forgetAccount';
import { RequestIds, browserStore, commandErrorText, type Unanswered } from './lib/requestIds';
import { answerable, toAttentionRequest } from './lib/serverAttention';
import { UnansweredRequests } from './components/UnansweredRequests';
import { isRunning, toAgentSession } from './lib/runtimeSessions';
import { detailSignature, keepNewer, mergeSession, orderedSessions } from './lib/workspaceStream';
import { useWorkspaceStream } from './lib/useWorkspaceStream';
import { sessionBadge } from './lib/sessionBadge';
import { useAttentionNotifications } from './lib/useAttentionNotifications';
import { NotificationSettings } from './components/NotificationSettings';
import { useAttemptStream } from './lib/useAttemptStream';
import { NewSessionPanel } from './components/NewSessionPanel';
import {
  AgentSession,
  AttentionRequest,
  BlockedResolutionAction,
  FloorId,
  InspectorTab,
  MultiAgentLayout,
  RoomId,
  SessionDraftState,
  TopSection,
  WorkItem,
  WorkspaceDataset,
  WorkspacePanelSlot,
  WorkspaceTab,
} from './types/agentHq';
import { UnifiedHUD, OrgSubTab } from './components/UnifiedHUD';
import { OfficeFloorplan } from './components/OfficeFloorplan';
import { InspectorPanel } from './components/InspectorPanel';
import { SecondaryViews } from './components/SecondaryViews';
import { CommunicationWorkspace } from './components/CommunicationWorkspace';
import { MultiAgentWorkspace } from './components/MultiAgentWorkspace';
import { getPrimaryAttention } from './lib/attention';
import {
  accountFromPrincipal,
  applyPermissionDecision,
  applyResolveBlockedRequest,
  applyUserInputReply,
  applyWorkReviewDecision,
  createEmptyDataset,
  getVisiblePanelLimit,
  markRequestProcessing,
} from './lib/workspace';


/** Where the user was: ids and view settings only, never text they typed. */
interface UiState {
  tab?: WorkspaceTab;
  sessionId?: string;
  floor?: FloorId;
  room?: RoomId;
  layout?: MultiAgentLayout;
  panels?: WorkspacePanelSlot[];
  focused?: string | null;
}

function readUiState(): UiState {
  try {
    const raw = window.sessionStorage.getItem(UI_STATE_KEY);
    return raw ? (JSON.parse(raw) as UiState) : {};
  } catch {
    return {};
  }
}

function LoginGate({
  initialError,
  onSuccess,
}: {
  initialError: string | null;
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
      await api.login(principal.trim(), password);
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

const requestIds = new RequestIds();

export default function App() {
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
  const [commNavigatorOpen, setCommNavigatorOpen] = useState<boolean>(true);

  const [selectedRoom, setSelectedRoom] = useState<RoomId>(() => readUiState().room ?? 'waiting');
  const [activeFloor, setActiveFloor] = useState<FloorId>(() => readUiState().floor ?? 'all');
  // Restored from sessionStorage after a reload; the session itself always comes from the server.
  const [activeSessionId, setActiveSessionId] = useState<string>(() => readUiState().sessionId ?? '');

  // Attention Center is closed by default and opens only by user interaction.
  const [attentionOpen, setAttentionOpen] = useState<boolean>(false);
  const [selectedRequestId, setSelectedRequestId] = useState<string | null>(null);
  const [scrollTrigger, setScrollTrigger] = useState<number>(0);

  // Multi-Agent Parallel Workspace state
  const [multiAgentLayout, setMultiAgentLayout] = useState<MultiAgentLayout>(
    () => readUiState().layout ?? 'quad',
  );
  const [previousMultiAgentLayout, setPreviousMultiAgentLayout] =
    useState<Exclude<MultiAgentLayout, 'focus'>>('quad');
  const [multiAgentPanels, setMultiAgentPanels] = useState<WorkspacePanelSlot[]>(
    () => readUiState().panels ?? [],
  );
  const [focusedPanelId, setFocusedPanelId] = useState<string | null>(
    () => readUiState().focused ?? null,
  );
  const [multiAgentNavigatorOpen, setMultiAgentNavigatorOpen] = useState<boolean>(true);
  const [multiAgentInspectorOpen, setMultiAgentInspectorOpen] = useState<boolean>(false);
  const [addSessionPickerOpen, setAddSessionPickerOpen] = useState<boolean>(false);
  const [pendingUnopenedRequest, setPendingUnopenedRequest] = useState<AttentionRequest | null>(
    null
  );

  // Per-session unsent drafts preserved across mode/layout/focus transitions without cross-session leakage
  const [sessionDrafts, setSessionDrafts] = useState<Record<string, SessionDraftState>>({});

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
  const [actionError, setActionError] = useState<string | null>(null);

  /** The state of a session each detail was last asked for. */
  const fetched = useRef(new Map<string, string>());
  const [detailRetry, setDetailRetry] = useState(0);
  const refreshDetail = useCallback(async (id: string) => {
    if (!id) return;
    try {
      const detail = await api.session(id);
      setSessionDetails((prev) => {
        const kept = keepNewer(prev[id], detail);
        return kept === prev[id] ? prev : { ...prev, [id]: kept };
      });
    } catch {
      // Keep what is known and ask again: the change that asked for it may not come twice.
      fetched.current.delete(id);
      window.setTimeout(() => setDetailRetry((n) => n + 1), 3_000);
    }
  }, []);

  // Requests without an answer, also from before a reload (E0403-R2). The server is asked what
  // became of them; nothing is sent again without the user.
  const [unanswered, setUnanswered] = useState<Unanswered[]>([]);
  const findUnanswered = useCallback(async () => {
    for (const r of requestIds.unanswered()) {
      if (r.parts[0] === 'stop') continue; // stopping again is safe
      try {
        const known = await api.findRequest(r.id);
        if (known.found) requestIds.forget(r.id);
      } catch {
        /* cannot ask: it stays */
      }
    }
    setUnanswered(requestIds.unanswered().filter((r) => r.parts[0] !== 'stop'));
  }, []);
  const principal = me?.principal;
  useEffect(() => {
    if (authStatus !== 'authed' || !principal) return;
    requestIds.use(browserStore(principal));
    void findUnanswered();
  }, [authStatus, principal, backendStatus, findUnanswered]);

  // One state for every mode (E05.02): sessions, what asks for a human and the counts, pushed by
  // the server. It is never seeded and never made up here.
  const refreshSessionRef = useRef<() => void>(() => {});
  const { workspace, loadMore } = useWorkspaceStream(
    authStatus === 'authed' ? (me?.principal ?? null) : null,
    () =>
      refreshSessionRef.current(),
  );
  const attention = workspace.attention;
  const summaries = orderedSessions(workspace);
  const sessionList = [
    ...summaries.map((s) => mergeSession(s, sessionDetails[s.id])),
    // Just answered by a request, or older than what was loaded: not in the stream (yet).
    ...Object.values(sessionDetails).filter((d) => !workspace.sessions[d.id]),
  ];
  const activeDetail = sessionList.find((s) => s.id === activeSessionId);
  const activeAttempts = activeDetail?.attempts ?? [];
  const latestAttempt = activeAttempts[activeAttempts.length - 1];
  const streamExecutorId =
    latestAttempt && !latestAttempt.terminal ? latestAttempt.executor_session_id : null;
  const liveStream = useAttemptStream(streamExecutorId, () => {
    void refreshDetail(activeSessionId);
  });

  const signedInAs = useRef<string | null>(null);
  const refreshSession = async () => {
    try {
      const meInfo = await api.me();
      // Another account: start the page over, so that nothing of the earlier one stays.
      if (signedInAs.current && signedInAs.current !== meInfo.principal) {
        forgetView(window.sessionStorage, window.localStorage);
        forgetUnanswered(window.localStorage, meInfo.principal);
        window.location.reload();
        return;
      }
      signedInAs.current = meInfo.principal;
      forgetUnanswered(window.localStorage, meInfo.principal);
      setMe(meInfo);
      setDataset((prev) => ({ ...prev, account: accountFromPrincipal(meInfo.principal) }));
      setAuthStatus('authed');
      setAuthError(null);
      const [ws, prof] = await Promise.all([
        api.workspaces().catch(() => ({ workspaces: [] as WorkspaceInfo[] })),
        api.agentProfile().catch(() => null),
      ]);
      setWorkspaces(ws.workspaces);
      setAgentProfile(prof);
    } catch (err) {
      const status = err instanceof ApiError ? err.status : null;
      const code = err instanceof ApiError ? err.code : undefined;
      const over = authAfterFailedCheck('loading', status, code) === 'anon';
      // The login ended: what it showed must not be there for whoever signs in next.
      if (over) forgetView(window.sessionStorage, window.localStorage);
      if (over && signedInAs.current) {
        window.location.reload();
        return;
      }
      if (over) setMe(null);
      setAuthStatus((previous) => authAfterFailedCheck(previous, status, code));
      setAuthError(
        over ? null : err instanceof Error ? err.message : 'Backend tidak terjangkau.',
      );
    }
  };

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

  // Transcripts are fetched only for the sessions on screen, and again only when their summary
  // shows that something changed.
  const onScreen = [
    activeSessionId,
    ...(workspaceTab === 'multi-agent' ? multiAgentPanels.map((p) => p.sessionId) : []),
  ].filter((id, i, all) => id && all.indexOf(id) === i);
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

  // What a running session uses is measured, not announced: looked at now and then.
  const activeRunning = Boolean(activeDetail && isRunning(activeDetail));
  useEffect(() => {
    if (authStatus !== 'authed' || !activeRunning) return;
    const timer = window.setInterval(() => void refreshDetail(activeSessionId), 10_000);
    return () => window.clearInterval(timer);
  }, [authStatus, activeRunning, activeSessionId, refreshDetail]);

  useEffect(() => {
    try {
      window.sessionStorage.setItem(
        UI_STATE_KEY,
        JSON.stringify({
          tab: workspaceTab,
          sessionId: activeSessionId,
          floor: activeFloor,
          room: selectedRoom,
          layout: multiAgentLayout,
          panels: multiAgentPanels,
          focused: focusedPanelId,
        } satisfies UiState),
      );
    } catch {
      /* storage unavailable: navigation state simply is not restored */
    }
  }, [workspaceTab, activeSessionId, activeFloor, selectedRoom, multiAgentLayout, multiAgentPanels, focusedPanelId]);

  const handleCreateSession = async (prompt: string, task?: { scope?: string; acceptance?: string }) => {
    if (!me?.workspace_id) {
      setActionError('Pilih workspace terdaftar dulu.');
      return;
    }
    setActionBusy(true);
    setActionError(null);
    try {
      const workspaceId = me.workspace_id;
      const created = await requestIds.run(['create', workspaceId, prompt, task ?? null], (id) =>
        api.createSession(workspaceId, prompt, id, task),
      );
      setSessionDetails((prev) => ({ ...prev, [created.id]: created }));
      setActiveSessionId(created.id);
      setComposingNew(false);
      setWorkspaceTab('communication');
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal memulai sesi.'));
      void findUnanswered();
    } finally {
      setActionBusy(false);
    }
  };

  const handleStopSession = async (sessionId: string) => {
    setActionBusy(true);
    setActionError(null);
    try {
      // A stop is for the instruction the user sees; a later one is a stop of its own.
      const attemptId = sessionDetails[sessionId]?.attempts?.at(-1)?.attempt_id;
      const updated = await requestIds.run(
        ['stop', sessionId, attemptId ?? null],
        (id) => api.cancelSession(sessionId, id, attemptId),
        true,
      );
      setSessionDetails((prev) => ({ ...prev, [sessionId]: updated }));
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal menghentikan sesi.'));
      void refreshDetail(sessionId);
    } finally {
      setActionBusy(false);
    }
  };

  const handleReplyPermission = async (sessionId: string, requestId: string, decision: 'once' | 'reject') => {
    setActionBusy(true);
    setActionError(null);
    try {
      const request = sessionDetails[sessionId]?.pending_permissions?.find((p) => p.id === requestId);
      const updated = await api.replyPermission(sessionId, requestId, decision, request?.attempt_id);
      setSessionDetails((prev) => ({ ...prev, [sessionId]: updated }));
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal mengirim keputusan izin.'));
      void refreshDetail(sessionId);
    } finally {
      setActionBusy(false);
    }
  };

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

  const handleLogout = async () => {
    try {
      await api.logout();
      forgetView(window.sessionStorage, window.localStorage);
      forgetUnanswered(window.localStorage);
      window.location.reload();
      return;
    } catch {
      // Local state is cleared either way; the server session is
      // revoked by the logout call when reachable.
    }
    setMe(null);
    setWorkspaces([]);
    setAgentProfile(null);
    setDataset(createEmptyDataset(accountFromPrincipal('')));
    setSessionDetails({});
    setActiveSessionId('');
    setComposingNew(false);
    setAttentionOpen(false);
    setAuthStatus('anon');
  };

  const retryUnanswered = async (r: Unanswered) => {
    setActionBusy(true);
    setActionError(null);
    try {
      const [kind, target, prompt, task] = r.parts as [string, string, string, { scope?: string; acceptance?: string } | null];
      const done = await requestIds.run(r.parts, (id) =>
        kind === 'create'
          ? api.createSession(target, prompt, id, task ?? undefined)
          : api.sendMessage(target, prompt, id),
      );
      setSessionDetails((prev) => ({ ...prev, [done.id]: done }));
      setActiveSessionId(done.id);
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal mengirim ulang.'));
    } finally {
      setActionBusy(false);
      void findUnanswered();
    }
  };

  const discardUnanswered = (r: Unanswered) => {
    requestIds.forget(r.id);
    void findUnanswered();
  };

  const actOnAttention = async (id: string, action: 'approve_once' | 'reject' | 'dismiss' | 'retry_now' | 'acknowledge') => {
    setActionBusy(true);
    setActionError(null);
    const sessionId = attention.find((i) => i.id === id)?.session_id;
    try {
      if (action === 'acknowledge') await api.acknowledgeAttention(id);
      else await api.respondAttention(id, action);
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal menjawab permintaan.'));
    } finally {
      setActionBusy(false);
      if (sessionId) void refreshDetail(sessionId);
    }
  };

  // Prevent duplicate concurrent submissions per request ID
  const inFlightDecisionsRef = useRef<Set<string>>(new Set());

  // Truthful surfaces: only real, server-recorded native sessions are shown. Seeded demo data
  // stays in `dataset` for internal handlers/tests and is never presented as activity.
  const uiSessions: AgentSession[] = sessionList.map((record) => {
    const session = toAgentSession(
      record,
      record.id === activeSessionId ? liveStream : null,
      dataset.account.username,
      agentProfile,
    );
    const stateBadge = sessionBadge(record, workspace.link);
    if (!session.runtime) return { ...session, stateBadge };
    const pendingPermissions = answerable(session.runtime.pendingPermissions, session.id, attention);
    return { ...session, stateBadge, runtime: { ...session.runtime, pendingPermissions } };
  });
  const uiAttentionRequests: AttentionRequest[] = attention.map((i) =>
    toAttentionRequest(
      i,
      sessionList.find((s) => s.id === i.session_id)?.workspace_name ?? '—',
      uiSessions.find((s) => s.id === i.session_id)?.agentName,
    ),
  );
  const uiWorkItems: WorkItem[] = [];
  const openFromNotification = useRef<(id: string) => void>(() => {});
  const notifications = useAttentionNotifications(
    attention,
    workspace.link === 'live',
    (i) => sessionList.find((s) => s.id === i.session_id)?.workspace_name ?? '—',
    (i) => openFromNotification.current(i.id),
  );
  const activeSession =
    uiSessions.find((s) => s.id === activeSessionId) ?? uiSessions[0];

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
    setPendingUnopenedRequest(null);
    setActiveSessionId(dataset.sessions[0]?.id ?? '');
  };

  const handleSelectAttentionRequest = (req: AttentionRequest) => {
    setAttentionOpen(false);
    setSelectedRequestId(req.id);
    setTopSection('command-center');

    if (workspaceTab === 'multi-agent') {
      const limit = getVisiblePanelLimit(multiAgentLayout);
      const visibleSlice = multiAgentPanels.slice(0, limit);
      const visibleMatch =
        multiAgentLayout === 'focus'
          ? visibleSlice.find(
              (p) => p.panelId === focusedPanelId && p.sessionId === req.sessionId
            )
          : visibleSlice.find((p) => p.sessionId === req.sessionId);

      if (visibleMatch) {
        setPendingUnopenedRequest(null);
        setFocusedPanelId(visibleMatch.panelId);
        setActiveSessionId(req.sessionId);
        setSelectedRoom(req.roomId);
        setScrollTrigger((n) => n + 1);
      } else {
        // Non-disruptive prompt so operator can open the session without losing existing panels
        setPendingUnopenedRequest(req);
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
      const match = multiAgentPanels.find((p) => p.sessionId === wi.sessionId);
      if (match) {
        setFocusedPanelId(match.panelId);
      } else {
        handleAddSessionToWorkspace(wi.sessionId);
      }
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

  const handleChangeMultiAgentLayout = (nextLayout: MultiAgentLayout) => {
    if (nextLayout === 'focus' && multiAgentLayout !== 'focus') {
      setPreviousMultiAgentLayout(multiAgentLayout);
    }
    setMultiAgentLayout(nextLayout);
  };

  const handleFocusMultiAgentPanel = (panelId: string, sessionId: string) => {
    setFocusedPanelId(panelId);
    setActiveSessionId(sessionId);
  };

  const handleAssignPanelSession = (panelId: string, sessionId: string) => {
    setMultiAgentPanels((prev) =>
      prev.map((p) => (p.panelId === panelId ? { ...p, sessionId } : p))
    );
    setFocusedPanelId(panelId);
    setActiveSessionId(sessionId);
  };

  const handleReorderPanel = (panelId: string, direction: -1 | 1) => {
    setMultiAgentPanels((prev) => {
      const idx = prev.findIndex((p) => p.panelId === panelId);
      if (idx < 0) return prev;
      const targetIdx = idx + direction;
      if (targetIdx < 0 || targetIdx >= prev.length) return prev;
      const copy = [...prev];
      const [moved] = copy.splice(idx, 1);
      copy.splice(targetIdx, 0, moved);
      return copy;
    });
  };

  const handleClosePanel = (panelId: string) => {
    setMultiAgentPanels((prev) => {
      const next = prev.filter((p) => p.panelId !== panelId);
      if (focusedPanelId === panelId) {
        const fallback = next[0];
        setFocusedPanelId(fallback?.panelId ?? null);
        if (fallback) {
          setActiveSessionId(fallback.sessionId);
        }
      }
      return next;
    });
    if (multiAgentLayout === 'focus') {
      setMultiAgentLayout(previousMultiAgentLayout);
    }
  };

  const handleAddSessionToWorkspace = (sessionId: string) => {
    const existing = multiAgentPanels.find((p) => p.sessionId === sessionId);
    if (existing) {
      setFocusedPanelId(existing.panelId);
      setActiveSessionId(sessionId);
      const existingIdx = multiAgentPanels.findIndex((p) => p.panelId === existing.panelId);
      if (multiAgentLayout === 'focus') {
        // Keep Focus View centered on the newly requested session
      } else if (existingIdx >= getVisiblePanelLimit(multiAgentLayout)) {
        setMultiAgentLayout(existingIdx >= 4 ? 'six' : 'quad');
      }
      return;
    }

    const newPanel: WorkspacePanelSlot = {
      panelId: `panel-${Date.now()}-${sessionId.slice(0, 6)}`,
      sessionId,
    };

    const nextCount = multiAgentPanels.length + 1;
    setMultiAgentPanels((prev) => [...prev, newPanel]);
    setFocusedPanelId(newPanel.panelId);
    setActiveSessionId(sessionId);

    if (multiAgentLayout !== 'focus') {
      if (nextCount > 4 && multiAgentLayout !== 'six') {
        setMultiAgentLayout('six');
      } else if (nextCount > 2 && multiAgentLayout === 'dual') {
        setMultiAgentLayout('quad');
      }
    }
  };

  const handleRemoveSessionFromWorkspace = (sessionId: string) => {
    const match = multiAgentPanels.find((p) => p.sessionId === sessionId);
    if (match) {
      handleClosePanel(match.panelId);
    }
  };

  const handleToggleFocusPanel = (panelId: string) => {
    const slot = multiAgentPanels.find((p) => p.panelId === panelId);
    if (slot) {
      setFocusedPanelId(panelId);
      setActiveSessionId(slot.sessionId);
    }
    if (multiAgentLayout === 'focus') {
      setMultiAgentLayout(previousMultiAgentLayout);
    } else {
      setPreviousMultiAgentLayout(multiAgentLayout);
      setMultiAgentLayout('focus');
    }
  };

  const handleOpenRequestedSessionInMultiAgent = (req: AttentionRequest) => {
    setPendingUnopenedRequest(null);
    handleAddSessionToWorkspace(req.sessionId);
    setSelectedRequestId(req.id);
    setScrollTrigger((n) => n + 1);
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

  const handleSendMessage = async (sessionId: string, text: string) => {
    setActionBusy(true);
    setActionError(null);
    try {
      const updated = await requestIds.run(['message', sessionId, text], (id) =>
        api.sendMessage(sessionId, text, id),
      );
      setSessionDetails((prev) => ({ ...prev, [sessionId]: updated }));
    } catch (err) {
      setActionError(commandErrorText(err, 'Gagal mengirim instruksi.'));
      void findUnanswered();
      void refreshDetail(sessionId);
    } finally {
      setActionBusy(false);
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
    return <LoginGate initialError={authError} onSuccess={refreshSession} />;
  }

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
          setPendingUnopenedRequest(null);
          setAddSessionPickerOpen(false);
          setWorkspaceTab(tab);
        }}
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
        attentionBusy={actionBusy}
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
        inspectorOpen={inspectorOpen}
        onToggleInspector={() => {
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
          setInspectorOpen(false);
          setSplitView(false);
        }}
        multiAgentLayout={multiAgentLayout}
        onChangeMultiAgentLayout={handleChangeMultiAgentLayout}
        multiAgentNavigatorOpen={multiAgentNavigatorOpen}
        onToggleMultiAgentNavigator={() => setMultiAgentNavigatorOpen((o) => !o)}
        multiAgentInspectorOpen={multiAgentInspectorOpen}
        onToggleMultiAgentInspector={() => setMultiAgentInspectorOpen((o) => !o)}
        onOpenAddSessionPicker={() => setAddSessionPickerOpen(true)}
      />

      {me && (
        <div className="flex flex-wrap items-center gap-3 px-4 py-1.5 border-b border-hq-gunmetal/55 bg-hq-deep text-xs text-hq-platinum/85 shrink-0">
          <span>{me.principal}</span>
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
          <span title="Konfigurasi profil agen dari database. Ini bukan sesi agent yang berjalan.">
            {agentProfile
              ? `Profil agen: ${agentProfile.display_name} · revisi ${agentProfile.revision}`
              : 'Profil agen belum tersedia'}
          </span>
          <span title="Jumlah sesi native OpenCode yang tercatat di server (bukan jumlah proses aktif).">
            Sesi native: {workspace.counts?.total ?? uiSessions.length}
          </span>
          {workspace.next && (
            <button
              type="button"
              className="px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20"
              onClick={() => void loadMore().catch(() => setActionError('Gagal memuat sesi lama.'))}
            >
              Muat sesi lebih lama ({uiSessions.length} tampil)
            </button>
          )}
          <button
            type="button"
            className="px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20"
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
          {actionError && (
            <span role="alert" className="text-red-300">
              {actionError}
            </span>
          )}
          <button
            type="button"
            className="ml-auto px-2 py-1 rounded border border-hq-gunmetal/70 hover:bg-hq-gold-primary/20"
            onClick={() => {
              void handleLogout();
            }}
          >
            Logout
          </button>
        </div>
      )}

      <UnansweredRequests
        requests={unanswered}
        busy={actionBusy}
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
            inspectorOpen={inspectorOpen}
            onToggleInspector={() => {
              const next = !inspectorOpen;
              setInspectorOpen(next);
              setSplitView(next);
            }}
            highlightedRequestId={selectedRequestId}
            scrollTrigger={scrollTrigger}
            onSelectSession={(sessionId) => {
              setActiveSessionId(sessionId);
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
            onSendMessage={(sessionId, text) => {
              void handleSendMessage(sessionId, text);
            }}
            onStopSession={(sessionId) => {
              void handleStopSession(sessionId);
            }}
            onReplyPermission={(sessionId, requestId, decision) => {
              void handleReplyPermission(sessionId, requestId, decision);
            }}
            actionBusy={actionBusy}
            newSession={
              composingNew || uiSessions.length === 0 ? (
                <NewSessionPanel
                  workspaceName={workspaces.find((w) => w.id === me?.workspace_id)?.name ?? null}
                  busy={actionBusy}
                  error={actionError}
                  onCreate={(prompt, task) => {
                    void handleCreateSession(prompt, task);
                  }}
                  onCancel={uiSessions.length > 0 ? () => setComposingNew(false) : undefined}
                />
              ) : undefined
            }
            onPermissionDecision={handlePermissionDecision}
            onUserInputReply={handleUserInputReply}
            onResolveBlockedRequest={handleResolveBlockedRequest}
            onWorkReviewDecision={handleWorkReviewDecision}
          />
        </main>
      ) : workspaceTab === 'multi-agent' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <MultiAgentWorkspace
            sessions={uiSessions}
            activeSessionId={activeSessionId}
            currentUsername={dataset.account.username}
            attentionRequests={uiAttentionRequests}
            workItems={uiWorkItems}
            evidenceRecords={[]}
            tasks={[]}
            layout={multiAgentLayout}
            previousLayout={previousMultiAgentLayout}
            panels={multiAgentPanels}
            focusedPanelId={focusedPanelId}
            navigatorOpen={multiAgentNavigatorOpen}
            onToggleNavigator={() => setMultiAgentNavigatorOpen((o) => !o)}
            addPickerOpen={addSessionPickerOpen}
            onSetAddPickerOpen={setAddSessionPickerOpen}
            inspectorOpen={multiAgentInspectorOpen}
            onToggleInspector={() => setMultiAgentInspectorOpen((o) => !o)}
            highlightedRequestId={selectedRequestId}
            scrollTrigger={scrollTrigger}
            sessionDrafts={sessionDrafts}
            pendingUnopenedRequest={pendingUnopenedRequest}
            onDismissPendingUnopenedRequest={() => setPendingUnopenedRequest(null)}
            onOpenRequestedSession={handleOpenRequestedSessionInMultiAgent}
            onDraftChange={handleDraftChange}
            onFocusPanel={handleFocusMultiAgentPanel}
            onAssignPanelSession={handleAssignPanelSession}
            onReorderPanel={handleReorderPanel}
            onClosePanel={handleClosePanel}
            onAddSessionToWorkspace={handleAddSessionToWorkspace}
            onRemoveSessionFromWorkspace={handleRemoveSessionFromWorkspace}
            onToggleFocusPanel={handleToggleFocusPanel}
            onFocusRequestInSession={(req) => {
              setSelectedRequestId(req.id);
              setScrollTrigger((n) => n + 1);
            }}
            onOpenOrganization={() => {
              setAttentionOpen(false);
              setTopSection('organization');
            }}
            onSendMessage={(sessionId, text) => {
              void handleSendMessage(sessionId, text);
            }}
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
            onOpenCommunication={(id) => {
              setActiveSessionId(id);
              setWorkspaceTab('communication');
            }}
            onOpenAttention={(id) => openFromNotification.current(id)}
            workItems={uiWorkItems}
          />

          {inspectorOpen && activeSession && (
            <InspectorPanel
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
              onSendMessage={(sessionId, text) => {
                void handleSendMessage(sessionId, text);
              }}
              onPermissionDecision={handlePermissionDecision}
              onUserInputReply={handleUserInputReply}
              onResolveBlockedRequest={handleResolveBlockedRequest}
              onWorkReviewDecision={handleWorkReviewDecision}
              expandedPopout={expandedPopout}
              actionBusy={actionBusy}
              onReplyPermission={(sessionId, requestId, decision) => {
                void handleReplyPermission(sessionId, requestId, decision);
              }}
              onTogglePopout={() => setExpandedPopout((e) => !e)}
            />
          )}
        </main>
      )}
    </div>
  );
}
