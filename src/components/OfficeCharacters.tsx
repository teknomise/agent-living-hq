// E05.03: the characters on the floorplan. What they show comes from `officeCharacters`; movement
// and animation are only how it is drawn.
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import {
  Check, Clock, FlaskConical, Gauge, HelpCircle, Loader, Pause, Pencil, Search, ShieldAlert,
  Square, Terminal, TriangleAlert, Unplug, X, Wrench, type LucideIcon,
} from 'lucide-react';
import type { Activity, Character } from '../lib/officeActivity';
import { lookOf } from '../lib/agentIdentity';
import { nameTags } from '../lib/nameTags';
import { AgentSprite } from './AgentSprite';
import { ENTRANCE, ROOM_RECTS, pointAlong, walkPath, type Overflow, type Placed, type Point } from '../lib/officeLayout';

const ICON: Record<Activity, LucideIcon> = {
  starting: Loader,
  working: Wrench,
  reading: Search,
  writing: Pencil,
  command: Terminal,
  test: FlaskConical,
  waiting_permission: ShieldAlert,
  queued: Clock,
  resource_blocked: Pause,
  quota_blocked: Gauge,
  stopping: Square,
  completed: Check,
  failed: X,
  cancelled: Square,
  disconnected: Unplug,
  unknown: HelpCircle,
};

export const ATTENTION_LABEL: Record<string, string> = {
  permission: 'Permintaan izin',
  recovery: 'Keadaan belum pasti',
  blocked: 'Instruksi terhambat',
  resource: 'Server perlu tindakan',
  failure: 'Eksekusi gagal',
  quota: 'Penyedia model perlu tindakan',
};

const ATTENTION: Record<string, { icon: LucideIcon; color: string }> = {
  permission: { icon: ShieldAlert, color: '#FFC83D' },
  recovery: { icon: HelpCircle, color: '#D5DFE5' },
  blocked: { icon: TriangleAlert, color: '#FB923C' },
  resource: { icon: TriangleAlert, color: '#FB923C' },
  quota: { icon: TriangleAlert, color: '#FB923C' },
  failure: { icon: TriangleAlert, color: '#F87171' },
};

const SPEED = 170;
/** The art is drawn 64 units tall; the furniture of the floorplan asks for a bit less. */
export const SPRITE_SCALE = 0.84;

function reducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/** Enter or space does what a click does. */
function press(act: () => void) {
  return (e: KeyboardEvent) => {
    if (e.code !== 'Enter' && e.code !== 'Space') return;
    e.preventDefault();
    act();
  };
}

/** Moves its children to `at`, walking there if it was somewhere else before. */
function Walker({ at, enter, still, children }: { at: Point; enter: boolean; still: boolean; children: ReactNode }) {
  const node = useRef<SVGGElement>(null);
  const here = useRef<Point>(enter && !still ? ENTRANCE : { x: at.x, y: at.y });
  useLayoutEffect(() => {
    const el = node.current;
    if (!el) return;
    const put = (p: Point) => {
      here.current = { x: p.x, y: p.y };
      el.setAttribute('transform', `translate(${p.x.toFixed(1)}, ${p.y.toFixed(1)})`);
    };
    const from = here.current;
    // Old data moves nobody: who was on the way stays where it got to.
    if (still) {
      put(from);
      return;
    }
    if (reducedMotion() || (from.x === at.x && from.y === at.y)) {
      put(at);
      return;
    }
    const path = walkPath(from, at);
    let distance = 0;
    let last = performance.now();
    let frame = 0;
    const step = (now: number) => {
      distance += (Math.min(64, now - last) / 1000) * SPEED;
      last = now;
      const p = pointAlong(path, distance);
      put(p);
      el.dataset.walking = p.done ? '' : p.facingRight ? 'right' : 'left';
      if (!p.done) frame = requestAnimationFrame(step);
    };
    put(from);
    frame = requestAnimationFrame(step);
    return () => {
      cancelAnimationFrame(frame);
      el.dataset.walking = '';
    };
  }, [at.x, at.y, still]);
  return (
    <g ref={node} className="hq-walker">
      {children}
    </g>
  );
}

interface OfficeCharactersProps {
  characters: Character[];
  placed: Placed[];
  overflow: Overflow[];
  selectedId: string | null;
  activeFloor: string;
  /** Whether what is shown is what the server says now. */
  link: 'connecting' | 'live' | 'stale';
  /** The room whose list of occupants is open. */
  openRoom: string | null;
  showLabels: boolean;
  onSelect: (c: Character) => void;
  onHover: (sessionId: string | null, el: Element | null) => void;
  onAttention: (c: Character) => void;
  onOverflow: (o: Overflow, el: Element) => void;
}

export function OfficeCharacters({
  characters, placed, overflow, selectedId, activeFloor, link, openRoom, showLabels, onSelect, onHover, onAttention, onOverflow,
}: OfficeCharactersProps) {
  const byId = new Map(characters.map((c) => [c.sessionId, c]));
  // Who was there when the office first heard from the server stands in place; only a session not
  // seen before walks in, not one that was merely not drawn for want of a place.
  const [ready, setReady] = useState(false);
  const known = useRef(new Set<string>());
  useEffect(() => {
    for (const c of characters) known.current.add(c.sessionId);
    if (link === 'live') setReady(true);
  });
  const opacity = (floor: string) => (activeFloor === 'all' || activeFloor === floor ? 1 : 0.32);
  // Upper floors first; on one floor from left to right, so that the drawing order is stable.
  const drawn = [...placed].sort((a, b) => a.y - b.y || a.x - b.x);

  // Names are sized for the screen, so the size the drawing has there is watched (zoom included).
  const root = useRef<SVGGElement>(null);
  const [scale, setScale] = useState(1);
  useLayoutEffect(() => {
    const svg = root.current?.ownerSVGElement;
    if (!svg) return;
    const measure = () => {
      const box = svg.getBoundingClientRect();
      const next = Math.min(box.width / 924, box.height / 537);
      if (next > 0) setScale((was) => (Math.abs(was - next) > 0.01 ? next : was));
    };
    measure();
    const watch = new ResizeObserver(measure);
    watch.observe(svg);
    return () => watch.disconnect();
  }, []);
  const names = nameTags(
    drawn.map((p) => ({ sessionId: p.sessionId, name: byId.get(p.sessionId)?.name ?? '', x: p.x, y: p.y })),
    scale,
  );

  return (
    <g ref={root}>
      {drawn.map((p) => {
        const c = byId.get(p.sessionId);
        if (!c) return null;
        const Icon = ICON[c.activity];
        const alert = c.attention ? ATTENTION[c.attention.kind] ?? ATTENTION.blocked : null;
        const asks = c.attention ? ATTENTION_LABEL[c.attention.kind] ?? 'Perlu perhatian' : '';
        const selected = c.sessionId === selectedId;
        const name = `${c.name}, ${c.label}${asks ? `, ${asks}` : ''}`;
        const floor = ROOM_RECTS[p.room].floor;
        const k = SPRITE_SCALE;
        const head = (p.seat ? 58 : 68) * k;
        const look = lookOf(c.sessionId);
        const label = names.get(c.sessionId)!;
        return (
          <Walker key={c.sessionId} at={p} enter={ready && !known.current.has(c.sessionId)} still={c.connection === 'stale'}>
            <g
              role="button"
              tabIndex={0}
              aria-label={name}
              aria-pressed={selected}
              data-character={c.sessionId}
              data-variant={look.preset}
              data-activity={c.activity}
              data-pose={c.pose}
              data-room={p.room}
              data-motion={c.motion}
              data-seat={p.seat ? '' : undefined}
              className={`hq-character cursor-pointer${c.motion === 'none' ? '' : ` hq-m-${c.motion}`}`}
              style={{ opacity: opacity(floor) }}
              onClick={(e) => {
                e.stopPropagation();
                onSelect(c);
              }}
              onKeyDown={press(() => onSelect(c))}
              onPointerEnter={(e) => e.pointerType !== 'touch' && onHover(c.sessionId, e.currentTarget)}
              onPointerLeave={(e) => e.pointerType !== 'touch' && onHover(null, null)}
              onFocus={(e) => onHover(c.sessionId, e.currentTarget)}
              onBlur={() => onHover(null, null)}
            >
              {selected && <ellipse className="hq-picked" cx="0" cy="-1" rx="17" ry="5.4" fill="#FFC83D" fillOpacity="0.22" stroke="#FFC83D" strokeWidth="2" />}
              {!p.seat && <ellipse cx="0" cy="-1" rx="11" ry="3" fill="#000" fillOpacity="0.34" />}
              <g transform={`scale(${k})`} className={c.connection === 'live' ? undefined : 'hq-faded'}>
                <AgentSprite look={look} pose={c.pose} back={p.back} />
              </g>
              {/* The character can be pointed at from its head down to its name. */}
              <rect x="-17" y={-head} width="34" height={head + (showLabels ? label.height + 1 : 2)} fill="transparent" />
            </g>
            {/* What stands in front of this spot, taken from the same artwork. It is outside the
                button: a clipped picture still counts in full towards the size of its group. */}
            {p.cover && (
              <g transform={`translate(${-p.x}, ${-p.y})`} className="hq-cover" aria-hidden="true" pointerEvents="none" style={{ opacity: opacity(floor) }}>
                <image href="/assets/office-floorplan-standby.png" x="10" y="117" width="924" height="537" preserveAspectRatio="none" clipPath={`url(#hq-cover-${p.room}-${p.spot})`} />
              </g>
            )}
            <g aria-hidden="true" pointerEvents="none" style={{ opacity: opacity(floor) }}>
              {/* What it is doing, by shape and not by colour alone. */}
              <g transform={`translate(7, ${-head + 17})`}>
                <circle cx="5.5" cy="5.5" r="6.6" fill="#08131F" stroke={c.connection === 'live' ? '#8293A3' : '#F87171'} strokeWidth="1"
                  strokeDasharray={c.connection === 'live' ? undefined : '2 2'} />
                <Icon x="1.5" y="1.5" width="8" height="8" color="#D5DFE5" strokeWidth={2.4} />
              </g>
              {showLabels && (
                <g className="hq-name" data-name={c.sessionId}>
                  <rect x={-label.width / 2} y="0.4" width={label.width} height={label.height} rx="2.6" fill="#08131F" fillOpacity="0.95" stroke={look.top} strokeWidth="0.9" />
                  <text className="font-mono" x="0" y={0.4 + label.height / 2} dominantBaseline="central" textAnchor="middle" fill="#FFFFFF" fontSize={label.fontSize} fontWeight="600">
                    {label.text}
                  </text>
                </g>
              )}
            </g>
            {c.attention && alert && (
              <g
                role="button"
                tabIndex={0}
                aria-label={`${asks}: ${c.name}`}
                data-attention={c.attention.id}
                className="hq-attention cursor-pointer"
                transform={`translate(0, ${-head - 6})`}
                style={{ opacity: opacity(floor) }}
                onClick={(e) => {
                  e.stopPropagation();
                  onAttention(c);
                }}
                onKeyDown={press(() => onAttention(c))}
              >
                <g className="hq-attention-pulse">
                  <circle r="8.6" fill="#1B160C" stroke={alert.color} strokeWidth="1.8" />
                  <alert.icon x="-5.5" y="-5.5" width="11" height="11" color={alert.color} strokeWidth={2.4} aria-hidden="true" />
                </g>
              </g>
            )}
          </Walker>
        );
      })}
      {overflow.map((o) => {
        const r = ROOM_RECTS[o.room];
        const drawnHere = new Set(placed.filter((p) => p.room === o.room).map((p) => p.sessionId));
        const asking = o.sessionIds.filter((id) => !drawnHere.has(id) && byId.get(id)?.attention).length;
        return (
          <g
            key={o.room}
            role="button"
            tabIndex={0}
            aria-label={`${o.hidden} agen lain di ruangan ini${asking ? `, ${asking} perlu perhatian` : ''}. Buka daftar semua ${o.sessionIds.length} penghuni`}
            aria-expanded={openRoom === o.room}
            data-overflow={o.room}
            className="cursor-pointer"
            transform={`translate(${r.x + r.w - 40}, ${r.y + 24})`}
            onClick={(e) => {
              e.stopPropagation();
              onOverflow(o, e.currentTarget);
            }}
            onKeyDown={(e) => press(() => onOverflow(o, e.currentTarget as Element))(e)}
          >
            <rect width="36" height="17" rx="8.5" fill="#08131F" stroke={asking ? '#FB923C' : '#FFC83D'} strokeWidth={asking ? 2.4 : 1.2} />
            <text x="18" y="12" textAnchor="middle" fill="#FFE394" fontSize="9.5" fontWeight="700" fontFamily="JetBrains Mono">
              +{o.hidden}
              {asking ? ' !' : ''}
            </text>
          </g>
        );
      })}
    </g>
  );
}
