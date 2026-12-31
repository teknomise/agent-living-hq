import { useState, useEffect, useLayoutEffect, useRef, useCallback } from 'react';
import { ROOM_DEFINITIONS } from '../data/rooms';
import { OfficeControlDock } from './OfficeControlDock';
import { countPendingWorkReviews } from '../lib/attention';
import type { AgentProfileInfo, ServerSession } from '../lib/api';
import { officeCharacters, type Character } from '../lib/officeActivity';
import { ROOM_RECTS, ROOM_SPOTS, placeCharacters, settleRooms, type Held, type Overflow } from '../lib/officeLayout';
import { OfficeCharacters } from './OfficeCharacters';
import { OfficeAgentCard, type Anchor } from './OfficeAgentCard';
import {
  FloorId,
  RoomId,
  WorkItem,
} from '../types/agentHq';

interface OfficeFloorplanProps {
  selectedRoom: RoomId;
  onSelectRoom: (roomId: RoomId) => void;
  activeFloor: FloorId;
  onChangeFloor: (floor: FloorId) => void;
  records: ServerSession[];
  profile?: AgentProfileInfo | null;
  link: 'connecting' | 'live' | 'stale';
  activeSessionId: string;
  onSelectSession: (id: string) => void;
  onOpenCommunication: (id: string) => void;
  onOpenAttention: (attentionId: string) => void;
  workItems: WorkItem[];
}

const FLOOR_BANDS: { id: 'F3' | 'F2' | 'F1'; y: number; h: number }[] = [
  { id: 'F3', y: 128, h: 174 },
  { id: 'F2', y: 304, h: 162 },
  { id: 'F1', y: 470, h: 170 },
];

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

export function OfficeFloorplan({
  selectedRoom,
  onSelectRoom,
  activeFloor,
  onChangeFloor,
  records,
  profile,
  link,
  activeSessionId,
  onSelectSession,
  onOpenCommunication,
  onOpenAttention,
  workItems,
}: OfficeFloorplanProps) {
  const [zoom, setZoom] = useState<number>(100);
  const [showLabels, setShowLabels] = useState<boolean>(true);
  const [hoveredRoom, setHoveredRoom] = useState<RoomId | null>(null);
  const [roomSearchOpen, setRoomSearchOpen] = useState<boolean>(false);
  const [roomQuery, setRoomQuery] = useState<string>('');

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

  // An ended session leaves after a while, also when nothing else changes.
  const [, tick] = useState(0);
  useEffect(() => {
    const timer = window.setInterval(() => tick((n) => n + 1), 20_000);
    return () => window.clearInterval(timer);
  }, []);
  const characters = officeCharacters(records, link, Date.now(), profile);

  // A room is kept for a moment between two kinds of work.
  const held = useRef<Held>(new Map());
  const settled = settleRooms(held.current, characters, Date.now());
  useEffect(() => {
    held.current = settled.held;
    if (settled.wakeAt === null) return;
    const later = window.setTimeout(() => tick((n) => n + 1), Math.max(0, settled.wakeAt - Date.now()) + 10);
    return () => window.clearTimeout(later);
  });
  // Who has a spot keeps it while in that room.
  const spots = useRef(new Map<string, { room: RoomId; spot: number }>());
  const { placed, overflow } = placeCharacters(
    characters.map((c) => ({ ...c, room: settled.rooms.get(c.sessionId) ?? c.room })),
    activeSessionId || null,
    spots.current,
  );
  useEffect(() => {
    spots.current = new Map(placed.map((p) => [p.sessionId, { room: p.room, spot: p.spot }]));
  });

  // The card of one agent: while pointed at or focused, or kept open after a click or tap.
  const [card, setCard] = useState<{ sessionId: string; anchor: Anchor; pinned: boolean } | null>(null);
  const [more, setMore] = useState<{ room: RoomId; anchor: Anchor } | null>(null);
  const leave = useRef<number | undefined>(undefined);
  const anchorOf = (el: Element): Anchor => {
    const box = el.getBoundingClientRect();
    const host = viewportRef.current!.parentElement!.getBoundingClientRect();
    return { left: box.left - host.left, right: box.right - host.left, top: box.top - host.top };
  };
  const stay = () => window.clearTimeout(leave.current);
  const fade = () => {
    stay();
    leave.current = window.setTimeout(() => setCard((c) => (c?.pinned ? c : null)), 250);
  };
  useEffect(() => stay, []);
  useEffect(() => {
    const escape = (e: KeyboardEvent) => {
      if (e.code !== 'Escape') return;
      setCard(null);
      setMore(null);
    };
    window.addEventListener('keydown', escape);
    return () => window.removeEventListener('keydown', escape);
  }, []);

  // Neither a card nor a list outlives what it is about.
  const cardGone = card !== null && !characters.some((c) => c.sessionId === card.sessionId);
  const listGone = more !== null && !overflow.some((o) => o.room === more.room);
  useEffect(() => {
    if (cardGone) setCard(null);
    if (listGone) setMore(null);
  }, [cardGone, listGone]);
  // The list is after the whole drawing in the page: the keyboard is taken to it and back.
  const list = useRef<HTMLDivElement>(null);
  const listOf = more?.room;
  useEffect(() => {
    if (!listOf) return;
    list.current?.querySelector('button')?.focus();
    return () => {
      if (list.current?.contains(document.activeElement) || document.activeElement === document.body) {
        svgRef.current?.querySelector<SVGElement>(`[data-overflow="${listOf}"]`)?.focus();
      }
    };
  }, [listOf]);

  const roomOf = (sessionId: string) => placed.find((p) => p.sessionId === sessionId)?.room;
  const select = (c: Character, el?: Element | null) => {
    onSelectSession(c.sessionId);
    onSelectRoom(roomOf(c.sessionId) ?? c.room);
    setMore(null);
    const node = el ?? svgRef.current?.querySelector(`[data-character="${c.sessionId}"]`);
    setCard(node ? { sessionId: c.sessionId, anchor: anchorOf(node), pinned: true } : null);
  };
  const openAttention = (c: Character) => {
    if (!c.attention) return;
    setCard(null);
    onOpenAttention(c.attention.id);
    onSelectRoom(roomOf(c.sessionId) ?? c.room);
  };

  const handleRoomClick = (roomId: RoomId) => {
    onSelectRoom(roomId);
    setCard(null);
    setMore(null);
    const here = placed.find((p) => p.room === roomId);
    if (here) onSelectSession(here.sessionId);
  };

  const filteredRooms = ROOM_DEFINITIONS.filter((r) =>
    r.label.toLowerCase().includes(roomQuery.toLowerCase())
  );

  const selectedRoomDef = ROOM_DEFINITIONS.find((r) => r.id === selectedRoom);

  // Who has ended only rests; it is not counted as a session at work.
  const roomSessionCounts = characters.reduce<Partial<Record<RoomId, number>>>((acc, c) => {
    if (c.activity === 'completed' || c.activity === 'cancelled' || c.activity === 'failed') return acc;
    const room = settled.rooms.get(c.sessionId) ?? c.room;
    acc[room] = (acc[room] ?? 0) + 1;
    return acc;
  }, {});

  const handleCloseRoomSearch = useCallback(() => {
    setRoomSearchOpen(false);
  }, []);

  const pendingWorkReviewsCount = countPendingWorkReviews(workItems);

  return (
    <section
      ref={sectionRef}
      className="relative flex-1 min-w-0 min-h-0 flex flex-col bg-hq-deep overflow-hidden"
    >
      {/* Main Canvas Area — occupies remaining flexible space between Unified HUD and Office Control Dock */}
      <div className="relative flex-1 min-h-0 flex flex-col px-1 pt-1 pb-1 overflow-hidden">
        <div
          ref={viewportRef}
          className="relative flex-1 min-h-0 rounded-xl bg-[#07111C] border border-hq-gunmetal/55 shadow-[inset_0_0_40px_rgba(3,8,15,0.75)] overflow-auto p-0.5 flex"
        >
          <div
            className="relative m-auto shrink-0 flex items-center justify-center"
            style={{
              width: `${zoom}%`,
              height: `${zoom}%`,
            }}
          >
            {/* The shadow of the building, on its own layer: on the moving drawing it would be blurred anew every frame. */}
            <svg
              aria-hidden="true"
              viewBox="10 117 924 537"
              preserveAspectRatio="xMidYMid meet"
              className="absolute inset-0 w-full h-full pointer-events-none overflow-visible"
            >
              {/* Soft edge from stacked shapes, without a filter. */}
              {[24, 19, 14, 10, 6, 3].map((spread) => (
                <rect key={spread} x={12 - spread} y={119 + 14 - spread} width={920 + 2 * spread} height={533 + 2 * spread} rx={12 + spread} fill="#000000" fillOpacity="0.14" />
              ))}
            </svg>
            <svg
              ref={svgRef}
              viewBox="10 117 924 537"
              className="relative w-full h-full max-w-full max-h-full select-none"
              preserveAspectRatio="xMidYMid meet"
            >
                <defs>
                  {Object.entries(ROOM_SPOTS).flatMap(([room, all]) =>
                    all.map(
                      (s, i) =>
                        s.cover && (
                          <clipPath key={`${room}-${i}`} id={`hq-cover-${room}-${i}`}>
                            <rect x={s.cover.x} y={s.cover.y} width={s.cover.w} height={s.cover.h} />
                          </clipPath>
                        ),
                    ),
                  )}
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
                        onClick={() => handleRoomClick(room.id)}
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
                            {`${room.label} (${room.floor}) · ${roomSessionCount} sesi di ruangan ini`}
                          </title>
                        </rect>

                        {/* Dynamic Research / Operations Room Counter Overlay when session is active */}
                        {showLabels && room.id === 'research' && roomSessionCount > 0 && (
                          <g transform={`translate(${rect.x + 92}, ${rect.y + 10})`}>
                            <rect x="0" y="0" width="10" height="12" rx="2" fill="#1B2B3B" />
                            <text
                              x="5"
                              y="9.4"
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
                          <g transform={`translate(${rect.x + 100}, ${rect.y + 2.5})`}>
                            <rect x="0" y="0" width="10" height="12" rx="2" fill="#1B2B3B" />
                            <text
                              x="5"
                              y="9.4"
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

                        {showLabels && room.id === 'command' && roomSessionCount > 0 && (
                          <g transform="translate(601, 155)">
                            <rect x="0" y="0" width="10" height="12" rx="2" fill="#1B2B3B" />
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

                  <OfficeCharacters
                    characters={characters}
                    placed={placed}
                    overflow={overflow}
                    selectedId={activeSessionId || null}
                    link={link}
                    openRoom={more?.room ?? null}
                    activeFloor={activeFloor}
                    showLabels={showLabels}
                    onSelect={(c) => select(c)}
                    onHover={(sessionId, el) => {
                      if (!sessionId || !el) return fade();
                      stay();
                      setCard((was) => (was?.pinned ? was : { sessionId, anchor: anchorOf(el), pinned: false }));
                    }}
                    onAttention={openAttention}
                    onOverflow={(o: Overflow, el) => {
                      setCard(null);
                      setMore({ room: o.room, anchor: anchorOf(el) });
                    }}
                  />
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
                Ruang: {selectedRoomDef.label}
              </div>
            )}
        </div>
        {(() => {
          const c = card && characters.find((x) => x.sessionId === card.sessionId);
          if (!card || !c) return null;
          return (
            <OfficeAgentCard
              character={c}
              anchor={card.anchor}
              pinned={card.pinned}
              onClose={() => setCard(null)}
              onOpenCommunication={() => onOpenCommunication(c.sessionId)}
              onOpenAttention={() => openAttention(c)}
              onPointerEnter={stay}
              onPointerLeave={fade}
            />
          );
        })()}
        {more && (
          <div
            ref={list}
            role="dialog"
            aria-label="Penghuni ruangan ini"
            className="absolute z-30 w-72 max-h-80 overflow-y-auto rounded-lg bg-[#0E1C2B] border border-hq-gunmetal/85 shadow-2xl p-1.5"
            style={{ left: Math.max(6, more.anchor.right - 288), top: Math.min(more.anchor.top + 22, 160) }}
          >
            <div className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-hq-muted">
              {ROOM_DEFINITIONS.find((r) => r.id === more.room)?.label} · {overflow.find((o) => o.room === more.room)?.sessionIds.length ?? 0} agen
            </div>
            {(overflow.find((o) => o.room === more.room)?.sessionIds ?? []).map((id) => {
              const c = characters.find((x) => x.sessionId === id);
              return (
                c && (
                  <button
                    key={id}
                    type="button"
                    onClick={() => select(c)}
                    className="w-full px-2 py-1 text-left text-[11.5px] rounded-md hover:bg-hq-elevated text-hq-platinum cursor-pointer"
                  >
                    <span className="font-semibold">{c.name}</span>
                    <span className="text-hq-muted"> · {c.label}</span>
                    {c.attention && <span className="text-hq-gold-primary"> · perlu perhatian</span>}
                  </button>
                )
              );
            })}
          </div>
        )}
      </div>

      {roomSearchOpen && (
        <div className="hq-popover-enter absolute bottom-14 right-2 sm:right-3 z-40 w-64 max-w-[calc(100%-1rem)] rounded-xl hq-surface-panel border border-hq-gunmetal/85 shadow-2xl p-2.5">
          <input
            type="text"
            autoFocus
            value={roomQuery}
            onChange={(e) => setRoomQuery(e.target.value)}
            placeholder="Cari ruangan..."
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
