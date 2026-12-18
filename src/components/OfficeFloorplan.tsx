import { useState, useEffect, useLayoutEffect, useRef, useCallback } from 'react';
import { ROOM_DEFINITIONS } from '../data/rooms';
import { OfficeControlDock } from './OfficeControlDock';
import {
  ATTENTION_TYPE_PRIORITY,
  UNRESOLVED_REQUEST_STATUSES,
  countPendingWorkReviews,
  getPrimaryAttention,
} from '../lib/attention';
import {
  AgentSession,
  AttentionRequest,
  AttentionRequestType,
  FloorId,
  RoomId,
  WorkItem,
} from '../types/agentHq';

interface OfficeFloorplanProps {
  selectedRoom: RoomId;
  onSelectRoom: (roomId: RoomId) => void;
  activeFloor: FloorId;
  onChangeFloor: (floor: FloorId) => void;
  sessions: AgentSession[];
  activeSessionId: string;
  onSelectSession: (id: string) => void;
  attentionRequests: AttentionRequest[];
  workItems: WorkItem[];
  selectedRequestId: string | null;
}

const ROOM_RECTS: Record<
  RoomId,
  { x: number; y: number; w: number; h: number; floor: 'F3' | 'F2' | 'F1' }
> = {
  planning: { x: 25, y: 132, w: 201, h: 166, floor: 'F3' },
  meeting: { x: 230, y: 132, w: 184, h: 166, floor: 'F3' },
  command: { x: 499, y: 132, w: 247, h: 166, floor: 'F3' },
  focus: { x: 750, y: 132, w: 173, h: 166, floor: 'F3' },

  research: { x: 25, y: 309, w: 201, h: 152, floor: 'F2' },
  print: { x: 230, y: 309, w: 184, h: 152, floor: 'F2' },
  development: { x: 499, y: 309, w: 247, h: 152, floor: 'F2' },
  pantry: { x: 750, y: 309, w: 173, h: 152, floor: 'F2' },

  operations: { x: 25, y: 474, w: 201, h: 162, floor: 'F1' },
  restroom: { x: 230, y: 474, w: 184, h: 162, floor: 'F1' },
  waiting: { x: 499, y: 474, w: 247, h: 162, floor: 'F1' },
  reception: { x: 750, y: 474, w: 173, h: 162, floor: 'F1' },
};

const FLOOR_BANDS: { id: 'F3' | 'F2' | 'F1'; y: number; h: number }[] = [
  { id: 'F3', y: 128, h: 174 },
  { id: 'F2', y: 304, h: 162 },
  { id: 'F1', y: 470, h: 170 },
];

const WAITING_WAYPOINTS = [523, 646, 588, 523, 672];

const QUICK_JUMP_ORDER: RoomId[] = [
  'command',
  'planning',
  'development',
  'research',
  'operations',
  'waiting',
  'reception',
];

const QUICK_JUMP_ROOMS = ROOM_DEFINITIONS.filter((r) => r.quickJump);

const ORDERED_QUICK_JUMPS = QUICK_JUMP_ORDER.flatMap((id) => {
  const room = QUICK_JUMP_ROOMS.find((r) => r.id === id);
  return room ? [room] : [];
});

function getAttentionBadgeConfig(type: AttentionRequestType): {
  label: string;
  stroke: string;
  fill: string;
  text: string;
  dot: string;
} {
  switch (type) {
    case 'permission_required':
      return {
        label: 'Permission required',
        stroke: '#D8B56B',
        fill: '#1B160C',
        text: '#FFE394',
        dot: '#FFC83D',
      };
    case 'user_input_required':
      return {
        label: 'Awaiting user input',
        stroke: '#A78BFA',
        fill: '#18132B',
        text: '#DDD6FE',
        dot: '#A78BFA',
      };
    case 'work_ready_for_review':
      return {
        label: 'Ready for work review',
        stroke: '#34D399',
        fill: '#0D221A',
        text: '#A7F3D0',
        dot: '#34D399',
      };
    case 'execution_blocked':
      return {
        label: 'Execution blocked',
        stroke: '#FB923C',
        fill: '#23160F',
        text: '#FED7AA',
        dot: '#FB923C',
      };
    case 'execution_failed':
      return {
        label: 'Execution failed',
        stroke: '#F87171',
        fill: '#261216',
        text: '#FECACA',
        dot: '#F87171',
      };
    case 'delivery_uncertain':
      return {
        label: 'Delivery uncertain',
        stroke: '#8293A3',
        fill: '#13202E',
        text: '#D5DFE5',
        dot: '#8293A3',
      };
  }
}

export function OfficeFloorplan({
  selectedRoom,
  onSelectRoom,
  activeFloor,
  onChangeFloor,
  sessions,
  activeSessionId,
  onSelectSession,
  attentionRequests,
  workItems,
  selectedRequestId,
}: OfficeFloorplanProps) {
  const [zoom, setZoom] = useState<number>(100);
  const [showLabels, setShowLabels] = useState<boolean>(true);
  const [hoveredRoom, setHoveredRoom] = useState<RoomId | null>(null);
  const [roomSearchOpen, setRoomSearchOpen] = useState<boolean>(false);
  const [roomQuery, setRoomQuery] = useState<string>('');

  const [claudePos, setClaudePos] = useState<{
    x: number;
    y: number;
    facingRight: boolean;
    bob: number;
    isWalking: boolean;
    dotPhase: number;
  }>({
    x: 523,
    y: 563,
    facingRight: true,
    bob: 0,
    isWalking: false,
    dotPhase: 0,
  });

  const walkTargetRef = useRef<{ x: number; waypointIdx: number; pauseUntil: number }>({
    x: 646,
    waypointIdx: 1,
    pauseUntil: performance.now() + 1800,
  });
  const claudeXRef = useRef<number>(523);
  const svgRef = useRef<SVGSVGElement>(null);
  const sectionRef = useRef<HTMLElement>(null);
  const viewportRef = useRef<HTMLDivElement>(null);

  const [containerWidth, setContainerWidth] = useState<number>(() =>
    typeof window !== 'undefined' ? window.innerWidth : 1280
  );

  useLayoutEffect(() => {
    const sectionEl = sectionRef.current;
    if (!sectionEl) return;

    const measure = () => {
      const nextWidth = Math.round(sectionEl.getBoundingClientRect().width);
      if (nextWidth > 0) {
        setContainerWidth((prev) => (prev === nextWidth ? prev : nextWidth));
      }
    };

    measure();

    if (typeof ResizeObserver === 'undefined') {
      window.addEventListener('resize', measure);
      return () => window.removeEventListener('resize', measure);
    }

    const observer = new ResizeObserver(() => {
      measure();
    });
    observer.observe(sectionEl);
    return () => observer.disconnect();
  }, []);

  // Preserve zoom keyboard shortcuts (+ / -) without disrupting text input
  useEffect(() => {
    const handleKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === 'INPUT' ||
          target.tagName === 'TEXTAREA' ||
          target.isContentEditable)
      ) {
        return;
      }
      if (e.key === '+' || e.key === '=') {
        e.preventDefault();
        setZoom((z) => Math.min(160, z + 15));
      } else if (e.key === '-' || e.key === '_') {
        e.preventDefault();
        setZoom((z) => Math.max(70, z - 15));
      }
    };
    window.addEventListener('keydown', handleKey);
    return () => window.removeEventListener('keydown', handleKey);
  }, []);

  // AHQ-E02.1-R1 FIX-02: the Waiting Area character exists only for a real
  // waiting-area session; with none, the office stays still (standby).
  const hasWaitingSession = sessions.some(
    (s) => s.roomId === 'waiting' && s.status !== 'historical' && s.status !== 'disconnected'
  );

  useEffect(() => {
    if (!hasWaitingSession) return;
    let rafId = 0;
    let lastTime = performance.now();

    const tick = (now: number) => {
      const dt = Math.min(0.05, (now - lastTime) / 1000);
      lastTime = now;

      const target = walkTargetRef.current;
      const curX = claudeXRef.current;
      const diff = target.x - curX;

      if (now < target.pauseUntil) {
        const idleBob = Math.sin(now * 0.004) * 0.6;
        setClaudePos((prev) => ({
          ...prev,
          x: curX,
          bob: idleBob,
          isWalking: false,
          dotPhase: Math.floor(now / 360) % 3,
        }));
      } else if (Math.abs(diff) > 1.2) {
        const speed = 34;
        const step = Math.sign(diff) * Math.min(Math.abs(diff), speed * dt);
        const nextX = curX + step;
        claudeXRef.current = nextX;
        const walkBob = -Math.abs(Math.sin(now * 0.014)) * 2.4;

        setClaudePos({
          x: nextX,
          y: 563,
          facingRight: diff > 0,
          bob: walkBob,
          isWalking: true,
          dotPhase: Math.floor(now / 360) % 3,
        });
      } else {
        claudeXRef.current = target.x;
        const nextIdx = (target.waypointIdx + 1) % WAITING_WAYPOINTS.length;
        walkTargetRef.current = {
          x: WAITING_WAYPOINTS[nextIdx],
          waypointIdx: nextIdx,
          pauseUntil: now + 2200,
        };
      }

      rafId = requestAnimationFrame(tick);
    };

    rafId = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(rafId);
  }, [hasWaitingSession]);

  const activeFloorSessions = sessions.filter(
    (s) => s.status !== 'historical' && s.status !== 'disconnected'
  );

  const handleRoomClick = (roomId: RoomId, e?: React.MouseEvent<SVGElement>) => {
    onSelectRoom(roomId);
    const matchingAgent = activeFloorSessions.find((s) => s.roomId === roomId);
    if (matchingAgent) {
      onSelectSession(matchingAgent.id);
    }

    if (roomId === 'waiting' && e && svgRef.current) {
      const ctm = svgRef.current.getScreenCTM();
      if (ctm) {
        const pt = svgRef.current.createSVGPoint();
        pt.x = e.clientX;
        pt.y = e.clientY;
        const svgPt = pt.matrixTransform(ctm.inverse());
        const clampedX = Math.max(516, Math.min(685, svgPt.x - 16));
        walkTargetRef.current = {
          ...walkTargetRef.current,
          x: clampedX,
          pauseUntil: performance.now(),
        };
      }
    }
  };

  const filteredRooms = ROOM_DEFINITIONS.filter((r) =>
    r.label.toLowerCase().includes(roomQuery.toLowerCase())
  );

  const selectedRoomDef = ROOM_DEFINITIONS.find((r) => r.id === selectedRoom);

  const roomSessionCounts = activeFloorSessions.reduce<Partial<Record<RoomId, number>>>(
    (acc, session) => {
      acc[session.roomId] = (acc[session.roomId] ?? 0) + 1;
      return acc;
    },
    {}
  );

  const handleCloseRoomSearch = useCallback(() => {
    setRoomSearchOpen(false);
  }, []);

  const getPrimaryUnresolvedForSession = (sessionId: string): AttentionRequest | undefined =>
    getPrimaryAttention(
      attentionRequests,
      sessionId,
      UNRESOLVED_REQUEST_STATUSES,
      ATTENTION_TYPE_PRIORITY
    ).primary;

  const waitingSession = activeFloorSessions.find((s) => s.roomId === 'waiting');
  const devSession = activeFloorSessions.find((s) => s.roomId === 'development');
  const researchSession = activeFloorSessions.find((s) => s.roomId === 'research');
  const operationsSession = activeFloorSessions.find((s) => s.roomId === 'operations');

  const waitingAttention = waitingSession
    ? getPrimaryUnresolvedForSession(waitingSession.id)
    : undefined;
  const devAttention = devSession ? getPrimaryUnresolvedForSession(devSession.id) : undefined;
  const researchAttention = researchSession
    ? getPrimaryUnresolvedForSession(researchSession.id)
    : undefined;
  const operationsAttention = operationsSession
    ? getPrimaryUnresolvedForSession(operationsSession.id)
    : undefined;

  const isClaudeHighlighted =
    Boolean(waitingSession && activeSessionId === waitingSession.id) ||
    Boolean(
      selectedRequestId &&
        attentionRequests.some(
          (r) => r.id === selectedRequestId && r.sessionId === waitingSession?.id
        )
    );

  const isDevHighlighted =
    Boolean(devSession && activeSessionId === devSession.id) ||
    Boolean(
      selectedRequestId &&
        attentionRequests.some(
          (r) => r.id === selectedRequestId && r.sessionId === devSession?.id
        )
    );

  const pendingWorkReviewsCount = countPendingWorkReviews(workItems);

  return (
    <section
      ref={sectionRef}
      className="relative flex-1 min-w-0 min-h-0 flex flex-col bg-hq-deep overflow-hidden"
    >
      {/* Main Canvas Area — occupies remaining flexible space between Unified HUD and Office Control Dock */}
      <div className="flex-1 min-h-0 flex flex-col px-2 sm:px-3 pt-2 sm:pt-2.5 pb-2 overflow-hidden">
        <div
          ref={viewportRef}
          className="relative flex-1 min-h-0 rounded-xl bg-[#07111C] border border-hq-gunmetal/55 shadow-[inset_0_0_40px_rgba(3,8,15,0.75)] overflow-auto p-1 flex"
        >
          <div
            className="m-auto shrink-0 flex items-center justify-center"
            style={{
              width: `${zoom}%`,
              height: `${zoom}%`,
            }}
          >
            <svg
              ref={svgRef}
              viewBox="10 117 924 537"
              className="w-full h-full max-w-full max-h-full select-none drop-shadow-[0_16px_40px_rgba(0,0,0,0.75)]"
              preserveAspectRatio="xMidYMid meet"
            >
                <defs>
                  <clipPath id="buildingClip">
                    <rect x="12" y="119" width="920" height="533" rx="12" />
                  </clipPath>
                  <filter id="amberSelectionGlow" x="-15%" y="-15%" width="130%" height="130%">
                    <feGaussianBlur stdDeviation="3" result="blur" />
                    <feMerge>
                      <feMergeNode in="blur" />
                      <feMergeNode in="SourceGraphic" />
                    </feMerge>
                  </filter>
                  <radialGradient id="waitingWarmGlow" cx="50%" cy="22%" r="65%">
                    <stop offset="0%" stopColor="#FFC83D" stopOpacity="0.14" />
                    <stop offset="100%" stopColor="#FFC83D" stopOpacity="0" />
                  </radialGradient>
                  <radialGradient id="commandHoloGlow" cx="50%" cy="40%" r="60%">
                    <stop offset="0%" stopColor="#38BDF8" stopOpacity="0.11" />
                    <stop offset="100%" stopColor="#38BDF8" stopOpacity="0" />
                  </radialGradient>
                  <radialGradient id="researchStudyGlow" cx="55%" cy="35%" r="65%">
                    <stop offset="0%" stopColor="#38BDF8" stopOpacity="0.07" />
                    <stop offset="100%" stopColor="#08131F" stopOpacity="0" />
                  </radialGradient>
                  <radialGradient id="focusLampGlow" cx="65%" cy="30%" r="60%">
                    <stop offset="0%" stopColor="#D8B56B" stopOpacity="0.11" />
                    <stop offset="100%" stopColor="#D8B56B" stopOpacity="0" />
                  </radialGradient>
                </defs>

                <g clipPath="url(#buildingClip)">
                  <image
                    href="/assets/office-floorplan-standby.png"
                    x="10"
                    y="117"
                    width="924"
                    height="537"
                    preserveAspectRatio="none"
                  />

                  {/* Restrained Atmospheric Lighting Layers (preserve room visibility) */}
                  <g className="pointer-events-none">
                    <rect
                      x={ROOM_RECTS.command.x}
                      y={ROOM_RECTS.command.y}
                      width={ROOM_RECTS.command.w}
                      height={ROOM_RECTS.command.h}
                      fill="url(#commandHoloGlow)"
                    />
                    <rect
                      x={ROOM_RECTS.research.x}
                      y={ROOM_RECTS.research.y}
                      width={ROOM_RECTS.research.w}
                      height={ROOM_RECTS.research.h}
                      fill="url(#researchStudyGlow)"
                    />
                    <rect
                      x={ROOM_RECTS.focus.x}
                      y={ROOM_RECTS.focus.y}
                      width={ROOM_RECTS.focus.w}
                      height={ROOM_RECTS.focus.h}
                      fill="url(#focusLampGlow)"
                    />
                    <rect
                      x={ROOM_RECTS.waiting.x}
                      y={ROOM_RECTS.waiting.y}
                      width={ROOM_RECTS.waiting.w}
                      height={ROOM_RECTS.waiting.h}
                      fill="url(#waitingWarmGlow)"
                    />
                    {/* Operations rack status LEDs */}
                    <circle cx="52" cy="540" r="1.4" fill="#34D399" className="hq-ambient-led" />
                    <circle cx="52" cy="548" r="1.4" fill="#38BDF8" className="hq-ambient-led" />
                    <circle cx="195" cy="542" r="1.4" fill="#34D399" className="hq-ambient-led" />
                    <circle cx="195" cy="550" r="1.4" fill="#FFC83D" className="hq-ambient-led" />
                  </g>

                  {/* Command Center Room Display: Formal Work Review Count (no invented chart data) */}
                  <g
                    onClick={() => handleRoomClick('command')}
                    className="cursor-pointer"
                  >
                    <rect
                      x="572"
                      y="182"
                      width="47"
                      height="10"
                      rx="2"
                      fill="#08131F"
                      stroke="#405460"
                      strokeWidth="0.6"
                    />
                    <text
                      x="595.5"
                      y="189.3"
                      textAnchor="middle"
                      fill="#D5DFE5"
                      fontSize="6.2"
                      fontWeight="700"
                      letterSpacing="0.6"
                    >
                      APPROVALS
                    </text>
                    <circle
                      cx="595.5"
                      cy="204"
                      r="8.4"
                      fill="#08131F"
                      stroke={pendingWorkReviewsCount > 0 ? '#FFC83D' : '#405460'}
                      strokeWidth="1.4"
                    />
                    <text
                      x="595.5"
                      y="207.4"
                      textAnchor="middle"
                      fill={pendingWorkReviewsCount > 0 ? '#FFC83D' : '#8293A3'}
                      fontSize="10"
                      fontWeight="700"
                      fontFamily="JetBrains Mono"
                    >
                      {pendingWorkReviewsCount}
                    </text>
                  </g>

                  {/* Interactive Room Hitboxes & Consistent Session Count Badges */}
                  {ROOM_DEFINITIONS.map((room) => {
                    const rect = ROOM_RECTS[room.id];
                    const isHovered = hoveredRoom === room.id;
                    const isSelected = selectedRoom === room.id;
                    const roomSessionCount = roomSessionCounts[room.id] ?? 0;

                    return (
                      <g
                        key={room.id}
                        onClick={(e) => handleRoomClick(room.id, e)}
                        onMouseEnter={() => setHoveredRoom(room.id)}
                        onMouseLeave={() => setHoveredRoom(null)}
                        className="cursor-pointer"
                      >
                        <rect
                          x={rect.x}
                          y={rect.y}
                          width={rect.w}
                          height={rect.h}
                          rx="4"
                          fill={isHovered && !isSelected ? '#fbbf24' : 'transparent'}
                          fillOpacity={isHovered && !isSelected ? 0.08 : 0}
                          stroke={isHovered && !isSelected ? '#f59e0b' : 'transparent'}
                          strokeOpacity={isHovered && !isSelected ? 0.65 : 0}
                          strokeWidth="2"
                        >
                          <title>
                            {`${room.label} (${room.floor}) · ${roomSessionCount} active session`}
                          </title>
                        </rect>

                        {/* Dynamic Research / Operations Room Counter Overlay when session is active */}
                        {showLabels && room.id === 'research' && roomSessionCount > 0 && (
                          <g transform={`translate(${rect.x + 111}, ${rect.y + 8})`}>
                            <rect x="0" y="0" width="14" height="14" rx="3" fill="#172232" />
                            <text
                              x="7"
                              y="10.2"
                              textAnchor="middle"
                              fill="#f3c465"
                              fontSize="8.5"
                              fontWeight="700"
                              fontFamily="JetBrains Mono"
                            >
                              {roomSessionCount}
                            </text>
                          </g>
                        )}
                        {showLabels && room.id === 'operations' && roomSessionCount > 0 && (
                          <g transform={`translate(${rect.x + 119}, ${rect.y + 8})`}>
                            <rect x="0" y="0" width="14" height="14" rx="3" fill="#172232" />
                            <text
                              x="7"
                              y="10.2"
                              textAnchor="middle"
                              fill="#f3c465"
                              fontSize="8.5"
                              fontWeight="700"
                              fontFamily="JetBrains Mono"
                            >
                              {roomSessionCount}
                            </text>
                          </g>
                        )}

                        {/* The standby artwork bakes "0"; a real count replaces the digit. */}
                        {showLabels && room.id === 'development' && roomSessionCount > 0 && (
                          <g transform="translate(604, 321)">
                            <rect x="0" y="0" width="10" height="12" rx="2" fill="#1B2B3B" />
                            <text x="5" y="9.4" textAnchor="middle" fill="#f3c465" fontSize="8.5" fontWeight="700" fontFamily="JetBrains Mono">
                              {roomSessionCount}
                            </text>
                          </g>
                        )}
                        {showLabels && room.id === 'waiting' && roomSessionCount > 0 && (
                          <g transform="translate(586, 479)">
                            <rect x="0" y="0" width="10" height="12" rx="2" fill="#303539" />
                            <text x="5" y="9.4" textAnchor="middle" fill="#f3c465" fontSize="8.5" fontWeight="700" fontFamily="JetBrains Mono">
                              {roomSessionCount}
                            </text>
                          </g>
                        )}

                        {!showLabels && (
                          <rect
                            x={rect.x + 6}
                            y={rect.y + 4}
                            width={Math.min(rect.w - 14, room.label.length * 6.2 + 28)}
                            height="18"
                            rx="4"
                            fill="#162131"
                            fillOpacity="0.88"
                          />
                        )}
                      </g>
                    );
                  })}

                  {/* Research Room Agent Character (only when Research session exists; 1 character per session) */}
                  {researchSession && (
                    <g
                      onClick={() => handleRoomClick('research')}
                      className="cursor-pointer"
                      style={{
                        opacity: activeFloor === 'all' || activeFloor === 'F2' ? 1 : 0.32,
                        transition: 'opacity 200ms',
                      }}
                    >
                      {activeSessionId === researchSession.id && (
                        <ellipse
                          cx="143"
                          cy="432"
                          rx="16"
                          ry="5"
                          fill="#FFC83D"
                          fillOpacity="0.1"
                          stroke="#FFC83D"
                          strokeWidth="1.6"
                        />
                      )}
                      <ellipse cx="143" cy="431" rx="10.5" ry="2.8" fill="#000000" fillOpacity="0.35" />
                      <g transform="translate(133, 383)">
                        {/* Visor & Cap */}
                        <rect x="2" y="0" width="16" height="5" rx="2" fill="#0D9488" />
                        <rect x="3" y="4" width="14" height="9" rx="2" fill="#FDE6C4" />
                        <rect x="5" y="7" width="10" height="3" rx="1" fill="#192C3C" />
                        {/* Lab Coat / Jacket */}
                        <rect x="2" y="13" width="16" height="18" rx="3" fill="#115E59" />
                        <rect x="7" y="14" width="6" height="16" rx="1" fill="#34D399" fillOpacity="0.25" />
                        <rect x="4" y="31" width="4.5" height="10" rx="1" fill="#192C3C" />
                        <rect x="11.5" y="31" width="4.5" height="10" rx="1" fill="#192C3C" />
                      </g>
                      {showLabels && researchAttention && (() => {
                        const cfg = getAttentionBadgeConfig(researchAttention.type);
                        return (
                          <g transform="translate(81, 358)">
                            <rect
                              x="0"
                              y="0"
                              width="124"
                              height="18"
                              rx="9"
                              fill={cfg.fill}
                              fillOpacity="0.96"
                              stroke={cfg.stroke}
                              strokeWidth="1.15"
                            />
                            <circle cx="9.5" cy="9" r="2.4" fill={cfg.dot} />
                            <text x="17" y="12" fill={cfg.text} fontSize="7.9" fontWeight="600">
                              {cfg.label}
                            </text>
                          </g>
                        );
                      })()}
                    </g>
                  )}

                  {/* Operations Room Agent Character (1 character per active session) */}
                  {operationsSession && (
                    <g
                      onClick={() => handleRoomClick('operations')}
                      className="cursor-pointer"
                      style={{
                        opacity: activeFloor === 'all' || activeFloor === 'F1' ? 1 : 0.32,
                        transition: 'opacity 200ms',
                      }}
                    >
                      {activeSessionId === operationsSession.id && (
                        <ellipse
                          cx="148"
                          cy="598"
                          rx="16"
                          ry="5"
                          fill="#FFC83D"
                          fillOpacity="0.1"
                          stroke="#FFC83D"
                          strokeWidth="1.6"
                        />
                      )}
                      <ellipse cx="148" cy="597" rx="10.5" ry="2.8" fill="#000000" fillOpacity="0.35" />
                      <g transform="translate(138, 549)">
                        {/* Ops Headset & Suit */}
                        <rect x="2" y="0" width="16" height="5" rx="2" fill="#38BDF8" />
                        <rect x="3" y="4" width="14" height="9" rx="2" fill="#FDE6C4" />
                        <rect x="5" y="7" width="10" height="3" rx="1" fill="#0C1825" />
                        <rect x="2" y="13" width="16" height="18" rx="3" fill="#1E40AF" />
                        <rect x="5" y="16" width="10" height="4" rx="1" fill="#38BDF8" fillOpacity="0.3" />
                        <rect x="4" y="31" width="4.5" height="10" rx="1" fill="#192C3C" />
                        <rect x="11.5" y="31" width="4.5" height="10" rx="1" fill="#192C3C" />
                      </g>
                      {showLabels && operationsAttention && (() => {
                        const cfg = getAttentionBadgeConfig(operationsAttention.type);
                        return (
                          <g transform="translate(84, 524)">
                            <rect
                              x="0"
                              y="0"
                              width="126"
                              height="18"
                              rx="9"
                              fill={cfg.fill}
                              fillOpacity="0.96"
                              stroke={cfg.stroke}
                              strokeWidth="1.15"
                            />
                            <circle cx="9.5" cy="9" r="2.4" fill={cfg.dot} />
                            <text x="17" y="12" fill={cfg.text} fontSize="7.9" fontWeight="600">
                              {cfg.label}
                            </text>
                          </g>
                        );
                      })()}
                    </g>
                  )}

                  {/* Development Room session highlight & attention indicator (real session only) */}
                  {devSession && (
                    <g
                      onClick={() => handleRoomClick('development')}
                      className="cursor-pointer"
                      style={{
                        opacity: activeFloor === 'all' || activeFloor === 'F2' ? 1 : 0.32,
                      }}
                    >
                      <rect
                        x="555"
                        y="366"
                        width="135"
                        height="82"
                        rx="6"
                        fill="transparent"
                        stroke={isDevHighlighted ? '#FFC83D' : 'transparent'}
                        strokeWidth="1.6"
                        strokeDasharray="4 3"
                      >
                        <title>{`${devSession.agentName ?? 'Session'} · ${devSession.project} (Click to inspect session)`}</title>
                      </rect>

                      {showLabels && devAttention && (() => {
                        const cfg = getAttentionBadgeConfig(devAttention.type);
                        return (
                          <g transform="translate(566, 366)">
                            <rect
                              x="0"
                              y="0"
                              width="128"
                              height="18"
                              rx="9"
                              fill={cfg.fill}
                              fillOpacity="0.96"
                              stroke={cfg.stroke}
                              strokeWidth="1.15"
                            />
                            <circle cx="9.5" cy="9" r="2.4" fill={cfg.dot} />
                            <text x="17" y="12" fill={cfg.text} fontSize="7.9" fontWeight="600">
                              {cfg.label}
                            </text>
                          </g>
                        );
                      })()}
                    </g>
                  )}

                  {/* Animated Walking Claude Agent Sprite in Waiting Area: rendered ONLY for a real waiting-area session */}
                  {waitingSession && (
                  <g
                    className="cursor-pointer"
                    onClick={(e) => handleRoomClick('waiting', e)}
                    style={{
                      opacity: activeFloor === 'all' || activeFloor === 'F1' ? 1 : 0.32,
                      transition: 'opacity 200ms',
                    }}
                  >
                    {/* Active selection ground ring */}
                    {isClaudeHighlighted && (
                      <ellipse
                        cx={claudePos.x + 16}
                        cy={claudePos.y + 64}
                        rx="15"
                        ry="4.8"
                        fill="#FFC83D"
                        fillOpacity="0.1"
                        stroke="#FFC83D"
                        strokeWidth="1.6"
                      />
                    )}

                    {/* Soft floor shadow */}
                    <ellipse
                      cx={claudePos.x + 16}
                      cy={claudePos.y + 64}
                      rx={claudePos.isWalking ? 11 : 12.5}
                      ry="3.2"
                      fill="#000000"
                      fillOpacity="0.34"
                    />

                    {/* Sprite Image */}
                    <g
                      transform={`translate(${claudePos.x + (claudePos.facingRight ? 0 : 32)}, ${
                        claudePos.y + claudePos.bob
                      }) scale(${claudePos.facingRight ? 1 : -1}, 1)`}
                    >
                      <image
                        href="/assets/claude-waiting.png"
                        x="0"
                        y="0"
                        width="32"
                        height="66"
                        style={{ imageRendering: 'auto' }}
                      />
                    </g>

                    {/* Animated Speech Bubble (...) */}
                    <g
                      transform={`translate(${claudePos.x + 31}, ${
                        claudePos.y - 2 + claudePos.bob * 0.6
                      })`}
                    >
                      <rect
                        x="0"
                        y="0"
                        width="28"
                        height="16"
                        rx="5"
                        fill="#f8fafc"
                        stroke="#334155"
                        strokeWidth="1.2"
                      />
                      <polygon
                        points="3,13 -2,16 6,15"
                        fill="#f8fafc"
                        stroke="#334155"
                        strokeWidth="1"
                      />
                      <polygon points="4,12 0,15 7,14" fill="#f8fafc" />
                      {[0, 1, 2].map((dotIdx) => (
                        <circle
                          key={dotIdx}
                          cx={8 + dotIdx * 6}
                          cy={claudePos.dotPhase === dotIdx ? 6.8 : 8.2}
                          r="1.5"
                          fill={claudePos.dotPhase === dotIdx ? '#1e293b' : '#64748b'}
                        />
                      ))}
                    </g>

                    {/* Authoritative Attention Indicator Above Character */}
                    {showLabels && waitingAttention ? (
                      (() => {
                        const cfg = getAttentionBadgeConfig(waitingAttention.type);
                        return (
                          <g
                            transform={`translate(${Math.max(
                              503,
                              Math.min(612, claudePos.x - 18)
                            )}, ${claudePos.y - 22 + claudePos.bob * 0.4})`}
                          >
                            <rect
                              x="0"
                              y="0"
                              width="126"
                              height="19"
                              rx="9.5"
                              fill={cfg.fill}
                              fillOpacity="0.96"
                              stroke={cfg.stroke}
                              strokeWidth="1.2"
                            />
                            <circle cx="10" cy="9.5" r="2.6" fill={cfg.dot} />
                            <text x="18" y="12.5" fill={cfg.text} fontSize="8.3" fontWeight="700">
                              {cfg.label}
                            </text>
                          </g>
                        );
                      })()
                    ) : (
                      showLabels && (
                        <g
                          transform={`translate(${Math.max(
                            503,
                            Math.min(620, claudePos.x - 18)
                          )}, ${claudePos.y - 21 + claudePos.bob * 0.4})`}
                        >
                          <rect
                            x="0"
                            y="0"
                            width="126"
                            height="18"
                            rx="9"
                            fill="#0b111c"
                            fillOpacity="0.94"
                            stroke={isClaudeHighlighted ? '#f59e0b' : '#475569'}
                            strokeWidth="1"
                          />
                          <rect x="2.5" y="2.5" width="26" height="13" rx="6.5" fill="#ea580c" />
                          <text
                            x="15.5"
                            y="11.5"
                            textAnchor="middle"
                            fill="#ffffff"
                            fontSize="7.5"
                            fontWeight="700"
                          >
                            {waitingSession.shortTag}
                          </text>
                          <text x="33" y="11.5" fill="#f8fafc" fontSize="8.5" fontWeight="600">
                            {`${waitingSession.agentName ?? 'Session'} · ${waitingSession.project}`}
                          </text>
                          <circle cx="118" cy="9" r="2.3" fill="#c084fc" />
                        </g>
                      )
                    )}
                  </g>
                  )}

                  {/* Dim non-active floors when Floor filter is active */}
                  {activeFloor !== 'all' &&
                    FLOOR_BANDS.filter((b) => b.id !== activeFloor).map((band) => (
                      <rect
                        key={band.id}
                        x="12"
                        y={band.y}
                        width="920"
                        height={band.h}
                        fill="#080e18"
                        fillOpacity="0.68"
                        className="pointer-events-none transition-opacity duration-200"
                      />
                    ))}

                  {/* Dynamic selection frame: the ONLY selection highlight. It is drawn for the room that is actually
                      selected (including Waiting Area); the standby bitmap carries no baked-in frame. */}
                  {(() => {
                    const r = ROOM_RECTS[selectedRoom];
                    const x1 = r.x + 1;
                    const y1 = r.y + 1;
                    const x2 = r.x + r.w - 1;
                    const y2 = r.y + r.h - 1;
                    const arm = 12;
                    return (
                      <g className="pointer-events-none">
                        <rect
                          x={x1}
                          y={y1}
                          width={r.w - 2}
                          height={r.h - 2}
                          rx="5"
                          fill="none"
                          stroke="#D8B56B"
                          strokeWidth="2"
                          strokeOpacity="0.85"
                          filter="url(#amberSelectionGlow)"
                        />
                        <path
                          d={`M ${x1} ${y1 + arm} L ${x1} ${y1} L ${x1 + arm} ${y1} M ${x2 - arm} ${y1} L ${x2} ${y1} L ${x2} ${y1 + arm} M ${x1} ${y2 - arm} L ${x1} ${y2} L ${x1 + arm} ${y2} M ${x2 - arm} ${y2} L ${x2} ${y2} L ${x2} ${y2 - arm}`}
                          fill="none"
                          stroke="#FFC83D"
                          strokeWidth="2.8"
                          strokeLinecap="square"
                        />
                      </g>
                    );
                  })()}
                </g>
              </svg>
            </div>

            {hoveredRoom && hoveredRoom !== selectedRoom && (
              <div className="pointer-events-none absolute top-3 left-3 px-2.5 py-1 rounded-md bg-hq-canvas/92 border border-hq-gunmetal/75 text-[11px] font-medium text-hq-platinum shadow-md">
                {ROOM_DEFINITIONS.find((r) => r.id === hoveredRoom)?.label}
              </div>
            )}
            {selectedRoomDef && activeSessionId && selectedRoom !== 'waiting' && (
              <div className="pointer-events-none absolute top-3 right-3 px-2.5 py-1 rounded-md bg-gradient-to-b from-[#2A2416]/95 to-[#1A160E]/95 border border-hq-gold-warm/75 text-[11px] font-mono text-hq-gold-primary shadow-md">
                Focused: {selectedRoomDef.label}
              </div>
            )}
        </div>
      </div>

      {roomSearchOpen && (
        <div className="hq-popover-enter absolute bottom-14 right-2 sm:right-3 z-40 w-64 max-w-[calc(100%-1rem)] rounded-xl hq-surface-panel border border-hq-gunmetal/85 shadow-2xl p-2.5">
          <input
            type="text"
            autoFocus
            value={roomQuery}
            onChange={(e) => setRoomQuery(e.target.value)}
            placeholder="Jump to room..."
            className="w-full px-2.5 py-1.5 text-[12px] rounded-lg hq-surface-recessed border border-hq-gunmetal/70 text-hq-platinum placeholder:text-hq-muted/65 focus:outline-none focus:border-hq-gold-primary"
          />
          <div className="mt-1.5 max-h-40 overflow-y-auto space-y-0.5">
            {filteredRooms.map((r) => (
              <button
                key={r.id}
                type="button"
                onClick={() => {
                  handleRoomClick(r.id);
                  setRoomSearchOpen(false);
                  setRoomQuery('');
                }}
                className="w-full px-2 py-1.5 text-left text-[11.5px] rounded-md hover:bg-hq-elevated text-hq-platinum flex items-center justify-between cursor-pointer transition-colors"
              >
                <span>{r.label}</span>
                <span className="font-mono text-[10.5px] text-hq-muted">{r.floor}</span>
              </button>
            ))}
          </div>
        </div>
      )}

      {/* Adaptive Single-Row Office Control Dock */}
      <OfficeControlDock
        containerWidth={containerWidth}
        activeFloor={activeFloor}
        onChangeFloor={onChangeFloor}
        selectedRoom={selectedRoom}
        quickJumpRooms={ORDERED_QUICK_JUMPS}
        allRooms={ROOM_DEFINITIONS}
        roomSessionCounts={roomSessionCounts}
        onSelectRoom={(roomId) => handleRoomClick(roomId)}
        zoom={zoom}
        onZoomIn={() => setZoom((z) => Math.min(160, z + 15))}
        onZoomOut={() => setZoom((z) => Math.max(70, z - 15))}
        onResetView={() => {
          setZoom(100);
          onChangeFloor('all');
        }}
        showLabels={showLabels}
        onToggleLabels={() => setShowLabels((s) => !s)}
        roomSearchOpen={roomSearchOpen}
        onToggleRoomSearch={() => setRoomSearchOpen((o) => !o)}
        onCloseRoomSearch={handleCloseRoomSearch}
      />
    </section>
  );
}
