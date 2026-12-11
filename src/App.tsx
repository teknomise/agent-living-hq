import { useState, useRef } from 'react';
import { DEMO_WORKSPACE_SEED } from './data/demoData';
import {
  AttentionRequest,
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
  addAgentReply,
  addUserMessage,
  applyPermissionDecision,
  applyResolveBlockedRequest,
  applyUserInputReply,
  applyWorkReviewDecision,
  buildInitialPanels,
  cloneDataset,
  getVisiblePanelLimit,
  markMessageDelivered,
  markRequestProcessing,
} from './lib/workspace';

export default function App() {
  const [dataset, setDataset] = useState<WorkspaceDataset>(() =>
    cloneDataset(DEMO_WORKSPACE_SEED)
  );

  const [topSection, setTopSection] = useState<TopSection>('command-center');
  const [orgTab, setOrgTab] = useState<OrgSubTab>('overview');
  const [workspaceTab, setWorkspaceTab] = useState<WorkspaceTab>('office');
  const [splitView, setSplitView] = useState<boolean>(true);
  const [inspectorOpen, setInspectorOpen] = useState<boolean>(true);
  const [inspectorTab, setInspectorTab] = useState<InspectorTab>('conversation');
  const [expandedPopout, setExpandedPopout] = useState<boolean>(false);
  const [commNavigatorOpen, setCommNavigatorOpen] = useState<boolean>(true);

  const [selectedRoom, setSelectedRoom] = useState<RoomId>('waiting');
  const [activeFloor, setActiveFloor] = useState<FloorId>('all');
  const [activeSessionId, setActiveSessionId] = useState<string>(
    DEMO_WORKSPACE_SEED.sessions[0].id
  );

  const [attentionOpen, setAttentionOpen] = useState<boolean>(true);
  const [selectedRequestId, setSelectedRequestId] = useState<string | null>(
    DEMO_WORKSPACE_SEED.attentionRequests[0]?.id ?? null
  );
  const [scrollTrigger, setScrollTrigger] = useState<number>(0);

  // Multi-Agent Parallel Workspace state
  const [multiAgentLayout, setMultiAgentLayout] = useState<MultiAgentLayout>('quad');
  const [previousMultiAgentLayout, setPreviousMultiAgentLayout] =
    useState<Exclude<MultiAgentLayout, 'focus'>>('quad');
  const [multiAgentPanels, setMultiAgentPanels] = useState<WorkspacePanelSlot[]>(() =>
    buildInitialPanels(DEMO_WORKSPACE_SEED, 4)
  );
  const [focusedPanelId, setFocusedPanelId] = useState<string | null>(() =>
    buildInitialPanels(DEMO_WORKSPACE_SEED, 4)[0]?.panelId ?? null
  );
  const [multiAgentNavigatorOpen, setMultiAgentNavigatorOpen] = useState<boolean>(true);
  const [multiAgentInspectorOpen, setMultiAgentInspectorOpen] = useState<boolean>(false);
  const [addSessionPickerOpen, setAddSessionPickerOpen] = useState<boolean>(false);
  const [pendingUnopenedRequest, setPendingUnopenedRequest] = useState<AttentionRequest | null>(
    null
  );

  // Per-session unsent drafts preserved across mode/layout/focus transitions without cross-session leakage
  const [sessionDrafts, setSessionDrafts] = useState<Record<string, SessionDraftState>>({});

  // Prevent duplicate concurrent submissions per request ID
  const inFlightDecisionsRef = useRef<Set<string>>(new Set());

  const activeSession =
    dataset.sessions.find((s) => s.id === activeSessionId) ?? dataset.sessions[0];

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
    setActiveSessionId(dataset.sessions[0].id);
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
    action: 'retry' | 'dismiss'
  ) => {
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

  const handleSendMessage = (sessionId: string, text: string) => {
    const userEventMs = Date.now();
    const nowLabel = new Date(userEventMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    const msgId = `user-${crypto.randomUUID()}`;

    setDataset((prev) =>
      addUserMessage(prev, sessionId, text, msgId, `Today, ${nowLabel}`, userEventMs)
    );

    setTimeout(() => {
      setDataset((prev) => markMessageDelivered(prev, sessionId, msgId));
    }, 180);

    setTimeout(() => {
      const replyEventMs = Date.now();
      const replyTimestamp = `Today, ${new Date(replyEventMs).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })}`;
      setDataset((prev) =>
        addAgentReply(
          prev,
          sessionId,
          text,
          `agent-${crypto.randomUUID()}`,
          replyEventMs,
          replyTimestamp
        )
      );
    }, 500);
  };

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
        sessions={dataset.sessions}
        activeSessionId={activeSessionId}
        onSelectSession={setActiveSessionId}
        attentionRequests={dataset.attentionRequests}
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
        workItems={dataset.workItems}
        onSelectWorkItem={handleSelectWorkItem}
        tasks={dataset.tasks}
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

      {topSection === 'organization' ? (
        <SecondaryViews
          mode="organization"
          sessions={dataset.sessions}
          attentionRequests={dataset.attentionRequests}
          onJumpToSession={handleSelectRoomAndSession}
          onSelectAttentionRequest={handleSelectAttentionRequest}
          activeOrgTab={orgTab}
          onChangeOrgTab={setOrgTab}
        />
      ) : workspaceTab === 'communication' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <CommunicationWorkspace
            sessions={dataset.sessions}
            activeSession={activeSession}
            currentUsername={dataset.account.username}
            attentionRequests={dataset.attentionRequests}
            workItems={dataset.workItems}
            evidenceRecords={dataset.evidenceRecords}
            tasks={dataset.tasks}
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
            draft={sessionDrafts[activeSession.id]}
            onDraftChange={handleDraftChange}
            onSendMessage={handleSendMessage}
            onPermissionDecision={handlePermissionDecision}
            onUserInputReply={handleUserInputReply}
            onResolveBlockedRequest={handleResolveBlockedRequest}
            onWorkReviewDecision={handleWorkReviewDecision}
          />
        </main>
      ) : workspaceTab === 'multi-agent' ? (
        <main className="flex-1 min-h-0 flex flex-col overflow-hidden">
          <MultiAgentWorkspace
            sessions={dataset.sessions}
            activeSessionId={activeSessionId}
            currentUsername={dataset.account.username}
            attentionRequests={dataset.attentionRequests}
            workItems={dataset.workItems}
            evidenceRecords={dataset.evidenceRecords}
            tasks={dataset.tasks}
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
            onSendMessage={handleSendMessage}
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
            sessions={dataset.sessions}
            activeSessionId={activeSessionId}
            onSelectSession={setActiveSessionId}
            attentionRequests={dataset.attentionRequests}
            workItems={dataset.workItems}
            selectedRequestId={selectedRequestId}
          />

          {inspectorOpen && (
            <InspectorPanel
              session={activeSession}
              currentUsername={dataset.account.username}
              activeTab={inspectorTab}
              onChangeTab={setInspectorTab}
              attentionRequests={dataset.attentionRequests}
              workItems={dataset.workItems}
              evidenceRecords={dataset.evidenceRecords}
              highlightedRequestId={selectedRequestId}
              scrollTrigger={scrollTrigger}
              onClose={() => {
                setInspectorOpen(false);
                setSplitView(false);
              }}
              draft={sessionDrafts[activeSession.id]}
              onDraftChange={handleDraftChange}
              onSendMessage={handleSendMessage}
              onPermissionDecision={handlePermissionDecision}
              onUserInputReply={handleUserInputReply}
              onResolveBlockedRequest={handleResolveBlockedRequest}
              onWorkReviewDecision={handleWorkReviewDecision}
              expandedPopout={expandedPopout}
              onTogglePopout={() => setExpandedPopout((e) => !e)}
            />
          )}
        </main>
      )}
    </div>
  );
}
