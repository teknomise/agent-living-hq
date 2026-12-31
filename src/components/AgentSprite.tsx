// E05 batch 2.1: an agent drawn from parts, in the flat, outlined style of the office artwork.
// Original drawing made for this project. Feet at (0,0); about 64 units tall when standing.
import type { Look } from '../lib/agentIdentity';
import type { Pose } from '../lib/officeActivity';

const INK = '#141b29';
const line = { stroke: INK, strokeWidth: 1, strokeLinejoin: 'round' } as const;

function Legs({ look }: { look: Look }) {
  return (
    <>
      <g className="hq-stand">
        <g className="hq-leg-l">
          <rect x="-7" y="-21" width="6.4" height="19" rx="2" fill={look.legs} {...line} />
          <rect x="-8.4" y="-4" width="8" height="4.4" rx="2" fill={INK} />
        </g>
        <g className="hq-leg-r">
          <rect x="0.6" y="-21" width="6.4" height="19" rx="2" fill={look.legs} {...line} />
          <rect x="0.4" y="-4" width="8" height="4.4" rx="2" fill={INK} />
        </g>
      </g>
      <g className="hq-sit">
        <rect x="-10" y="-15" width="20" height="7" rx="3" fill={look.legs} {...line} />
        <rect x="-9" y="-10" width="5.6" height="9" rx="2" fill={look.legs} {...line} />
        <rect x="3.4" y="-10" width="5.6" height="9" rx="2" fill={look.legs} {...line} />
        <rect x="-10" y="-3.4" width="7.4" height="3.8" rx="1.8" fill={INK} />
        <rect x="2.6" y="-3.4" width="7.4" height="3.8" rx="1.8" fill={INK} />
      </g>
    </>
  );
}

function Torso({ look, back }: { look: Look; back: boolean }) {
  const inner = '#e9eef6';
  const base = look.outfit === 'vest' || look.outfit === 'overall' ? inner : look.top;
  return (
    <>
      <path d="M-10,-20 L-10,-36 C-10,-41 -6,-42 0,-42 C6,-42 10,-41 10,-36 L10,-20 C4,-18.5 -4,-18.5 -10,-20 Z" fill={base} {...line} />
      {look.outfit === 'vest' && <path d="M-10,-20 L-10,-36 L-5.5,-41 L0,-31 L5.5,-41 L10,-36 L10,-20 C4,-18.5 -4,-18.5 -10,-20 Z" fill={look.top} {...line} />}
      {look.outfit === 'overall' && (
        <path d="M-10,-20 L-10,-29 L-5,-30 L-6,-41 L-3.5,-41.5 L-3,-32 L3,-32 L3.5,-41.5 L6,-41 L5,-30 L10,-29 L10,-20 C4,-18.5 -4,-18.5 -10,-20 Z" fill={look.top} {...line} />
      )}
      {look.outfit === 'sweater' && <path d="M-10,-31 L10,-31 L10,-26.5 L-10,-26.5 Z" fill={inner} opacity="0.85" />}
      {!back && look.outfit === 'cardigan' && (
        <>
          <path d="M-3.4,-41.6 L0,-31 L3.4,-41.6 Z" fill={inner} />
          <path d="M0,-31 L0,-20" stroke={INK} strokeWidth="0.8" />
          <circle cx="2.2" cy="-28" r="1" fill={inner} />
          <circle cx="2.2" cy="-23.5" r="1" fill={inner} />
        </>
      )}
      {!back && look.outfit === 'shirt' && (
        <>
          <path d="M-5,-42 L0,-37 L-3,-35 Z" fill="#fff" {...line} />
          <path d="M5,-42 L0,-37 L3,-35 Z" fill="#fff" {...line} />
          <path d="M-1.4,-36 L1.4,-36 L2,-25 L0,-22.5 L-2,-25 Z" fill="#31456b" />
        </>
      )}
      {!back && look.outfit === 'jacket' && (
        <>
          <path d="M-4,-41.8 L0,-33 L4,-41.8 Z" fill={inner} />
          <path d="M0,-33 L0,-19.5" stroke="#cbd5e1" strokeWidth="1.1" />
          <path d="M-10,-33 L-5,-31 M10,-33 L5,-31" stroke={INK} strokeWidth="0.9" />
        </>
      )}
      {look.outfit === 'hoodie' &&
        (back ? (
          <path d="M-8,-41 C-8,-31 8,-31 8,-41 Z" fill={look.top} {...line} />
        ) : (
          <>
            <path d="M-6.5,-41.5 C-4,-36 4,-36 6.5,-41.5" fill="none" stroke={INK} strokeWidth="1.6" />
            <path d="M-2,-37 L-2.4,-30 M2,-37 L2.4,-30" stroke={inner} strokeWidth="0.9" />
            <path d="M-6,-27 L6,-27 L7.5,-21 L-7.5,-21 Z" fill="none" {...line} />
          </>
        ))}
      {!back && look.outfit === 'tee' && <circle cx="0" cy="-31" r="3" fill={inner} opacity="0.9" />}
      {!back && look.accessory === 'lanyard' && (
        <>
          <path d="M-4,-41 L0,-30 L4,-41" fill="none" stroke="#e0a930" strokeWidth="1.3" />
          <rect x="-2.6" y="-31" width="5.2" height="6.4" rx="0.8" fill="#f8fafc" {...line} />
        </>
      )}
      {look.accessory === 'scarf' && <path d="M-7,-43 C-3,-39 3,-39 7,-43 L7,-39 C3,-35.5 -3,-35.5 -7,-39 Z" fill="#d9483b" {...line} />}
    </>
  );
}

/** One arm from the shoulder to the hand. */
function Arm({ look, d, hand, className }: { look: Look; d: string; hand: [number, number]; className?: string }) {
  const sleeve = look.outfit === 'vest' || look.outfit === 'overall' ? '#e9eef6' : look.top;
  return (
    <g className={className}>
      <path d={d} fill="none" stroke={INK} strokeWidth="6.4" strokeLinecap="round" strokeLinejoin="round" />
      <path d={d} fill="none" stroke={look.outfit === 'tee' ? look.skin : sleeve} strokeWidth="4.6" strokeLinecap="round" strokeLinejoin="round" />
      <circle cx={hand[0]} cy={hand[1]} r="2.6" fill={look.skin} {...line} />
    </g>
  );
}

function Arms({ look, pose, back }: { look: Look; pose: Pose; back: boolean }) {
  const down = (
    <>
      <Arm look={look} d="M-9,-37 L-12,-29 L-11,-22" hand={[-11, -21]} className="hq-arm-l" />
      <Arm look={look} d="M9,-37 L12,-29 L11,-22" hand={[11, -21]} className="hq-arm-r" />
    </>
  );
  switch (pose) {
    case 'type':
      return (
        <>
          <Arm look={look} d={back ? 'M-9,-37 L-14,-30 L-9,-28' : 'M-9,-37 L-12,-29 L-4,-27'} hand={back ? [-8, -28] : [-3, -27]} className="hq-hand-l" />
          <Arm look={look} d={back ? 'M9,-37 L14,-30 L9,-28' : 'M9,-37 L12,-29 L4,-27'} hand={back ? [8, -28] : [3, -27]} className="hq-hand-r" />
        </>
      );
    case 'read':
      return (
        <>
          <Arm look={look} d="M-9,-37 L-12,-29 L-6,-28" hand={[-6, -28]} />
          <Arm look={look} d={back ? 'M9,-37 L15,-33 L14,-40' : 'M9,-37 L12,-29 L6,-28'} hand={back ? [14, -41] : [6, -28]} />
          <g className="hq-page">
            {back ? (
              <rect x="10" y="-50" width="10" height="8" rx="1" fill="#e9eef6" {...line} />
            ) : (
              <>
                <path d="M-8,-36 L0,-33.5 L8,-36 L8,-27 L0,-24.5 L-8,-27 Z" fill="#f8fafc" {...line} />
                <path d="M0,-33.5 L0,-24.5 M-6,-32.5 L-2,-31.3 M2,-31.3 L6,-32.5" stroke="#64748b" strokeWidth="0.7" />
              </>
            )}
          </g>
        </>
      );
    case 'watch':
      return back ? (
        down
      ) : (
        <>
          <Arm look={look} d="M-9,-37 L-11,-29 L4,-30" hand={[5, -30]} />
          <Arm look={look} d="M9,-37 L11,-27 L-4,-27" hand={[-5, -27]} />
        </>
      );
    case 'raise':
      return (
        <>
          <Arm look={look} d="M-9,-37 L-12,-29 L-11,-22" hand={[-11, -21]} />
          <Arm look={look} d="M9,-38 L16,-46 L15,-58" hand={[15, -60]} className="hq-wave" />
        </>
      );
    case 'rest':
      return (
        <>
          <Arm look={look} d="M-9,-37 L-12,-29 L-11,-22" hand={[-11, -21]} />
          <Arm look={look} d="M9,-37 L13,-30 L6,-29" hand={[6, -29]} />
          <g>
            <path d="M2,-35 L9,-35 L8.4,-28 L2.6,-28 Z" fill="#f8fafc" {...line} />
            <path className="hq-steam" d="M4,-37 C3,-39 5,-40 4,-42 M7,-37 C6,-39 8,-40 7,-42" fill="none" stroke="#cbd5e1" strokeWidth="0.8" />
          </g>
        </>
      );
    default:
      return down;
  }
}

function HairShape({ look, back }: { look: Look; back: boolean }) {
  const fill = look.hairColor;
  const cap = <path d="M-10.4,-1 C-11.5,-14 11.5,-14 10.4,-1 C7,-6 -4,-8 -10.4,-1 Z" fill={fill} {...line} />;
  switch (look.hair) {
    case 'short':
      return cap;
    case 'crop':
      return <path d="M-10,-3 C-9.5,-13 9.5,-13 10,-3 C5,-7.5 -5,-7.5 -10,-3 Z" fill={fill} {...line} />;
    case 'bob':
      return (
        <path d={back ? 'M-12,8 C-15,-15 15,-15 12,8 C4,11 -4,11 -12,8 Z' : 'M-12,8 C-15,-15 15,-15 12,8 L8,8 L8.6,-2 C3,-7 -4,-5 -8.6,-1 L-8,8 Z'} fill={fill} {...line} />
      );
    case 'long':
      return (
        <path d={back ? 'M-12,17 C-16,-16 16,-16 12,17 C4,20 -4,20 -12,17 Z' : 'M-12,17 C-16,-16 16,-16 12,17 L7,15 L8.6,-2 C3,-8 -4,-6 -8.6,-1 L-7,15 Z'} fill={fill} {...line} />
      );
    case 'bun':
      return (
        <>
          <circle cx="0" cy="-12.5" r="5" fill={fill} {...line} />
          {cap}
        </>
      );
    case 'ponytail':
      return (
        <>
          {cap}
          <path d="M7,-6 C18,-7 18,6 11,14 C13,5 10,0 7,-1 Z" fill={fill} {...line} />
        </>
      );
    case 'curly':
      return (
        <g fill={fill} {...line}>
          {[[-10, -1], [-8.6, -7], [-3.4, -10.6], [3.4, -10.6], [8.6, -7], [10, -1]].map(([cx, cy]) => (
            <circle key={cx} cx={cx} cy={cy} r="4.6" />
          ))}
        </g>
      );
    case 'spiky':
      return <path d="M-10.4,0 L-12,-9 L-7,-8.6 L-6,-16 L-0.5,-10.5 L4,-17 L6,-9.5 L12,-11 L10.4,0 C6,-6 -4,-7 -10.4,0 Z" fill={fill} {...line} />;
  }
}

function Face({ pose }: { pose: Pose }) {
  return (
    <>
      {pose === 'rest' ? (
        <path d="M-5.6,0 C-4.6,-2 -2.8,-2 -1.8,0 M1.8,0 C2.8,-2 4.6,-2 5.6,0" fill="none" stroke={INK} strokeWidth="1.1" />
      ) : (
        <>
          <circle cx="-3.6" cy="0" r="1.35" fill={INK} />
          <circle cx="3.6" cy="0" r="1.35" fill={INK} />
        </>
      )}
      {(pose === 'type' || pose === 'watch') && <path d="M-5.6,-3 L-2,-2.4 M5.6,-3 L2,-2.4" stroke={INK} strokeWidth="0.9" />}
      {pose === 'trouble' && <path d="M-5.6,-2.4 L-2,-3.8 M5.6,-2.4 L2,-3.8" stroke={INK} strokeWidth="0.9" />}
      {pose === 'raise' ? (
        <ellipse cx="0" cy="4.6" rx="1.7" ry="2" fill={INK} />
      ) : pose === 'trouble' ? (
        <path d="M-2.6,5.4 C-1,3.6 1,3.6 2.6,5.4" fill="none" stroke={INK} strokeWidth="1" />
      ) : pose === 'rest' ? (
        <path d="M-2.8,3.6 C-1,6 1,6 2.8,3.6" fill="none" stroke={INK} strokeWidth="1.1" />
      ) : (
        <path d="M-2,4.4 L2,4.4" stroke={INK} strokeWidth="1" />
      )}
    </>
  );
}

function Head({ look, pose, back }: { look: Look; pose: Pose; back: boolean }) {
  return (
    <g transform="translate(0,-51)">
      <g className="hq-head">
        <circle cx="-9.6" cy="1" r="2.2" fill={look.skin} {...line} />
        <circle cx="9.6" cy="1" r="2.2" fill={look.skin} {...line} />
        <circle cx="0" cy="0" r="10" fill={look.skin} {...line} />
        {back ? <circle cx="0" cy="-0.4" r="10" fill={look.hairColor} {...line} /> : <Face pose={pose} />}
        <HairShape look={look} back={back} />
        {look.accessory === 'glasses' && !back && (
          <g fill="none" stroke="#111827" strokeWidth="1">
            <circle cx="-3.8" cy="0" r="3" />
            <circle cx="3.8" cy="0" r="3" />
            <path d="M-0.8,0 L0.8,0" />
          </g>
        )}
        {look.accessory === 'headset' && (
          <g>
            <path d="M-11,0 C-12,-16 12,-16 11,0" fill="none" stroke="#111827" strokeWidth="2.2" />
            <rect x="-13" y="-3" width="4" height="7.4" rx="1.8" fill="#334155" {...line} />
            <rect x="9" y="-3" width="4" height="7.4" rx="1.8" fill="#334155" {...line} />
            {!back && <path d="M-11,4 C-10,8 -7,8 -4.6,7" fill="none" stroke="#111827" strokeWidth="1.2" />}
          </g>
        )}
        {look.accessory === 'cap' && (
          <g fill={look.top} {...line}>
            <path d="M-10.6,-4 C-10,-16 10,-16 10.6,-4 Z" />
            {!back && <path d="M-9,-4.6 L14,-4.6 C13,-1.8 6,-2.2 -9,-4.6 Z" />}
          </g>
        )}
        {look.accessory === 'beanie' && (
          <g {...line}>
            <path d="M-10.6,-4 C-11,-18 11,-18 10.6,-4 Z" fill="#c2562f" />
            <rect x="-11" y="-7.4" width="22" height="4.6" rx="2" fill="#9f4427" />
          </g>
        )}
        {look.accessory === 'bow' && <path d="M5,-10 L11,-14 L11,-6 L5,-10 L-1,-14 L-1,-6 Z" fill="#e8bd4f" {...line} />}
      </g>
    </g>
  );
}

export function AgentSprite({ look, pose, back = false }: { look: Look; pose: Pose; back?: boolean }) {
  // Raising a hand, it turns round to whoever is looking.
  const behind = back && pose !== 'raise' && pose !== 'trouble' && pose !== 'rest';
  return (
    <g transform={`scale(${look.build.w}, ${look.build.h})`}>
      <Legs look={look} />
      <g className="hq-upper">
        <g className="hq-body">
          <Torso look={look} back={behind} />
          <Head look={look} pose={pose} back={behind} />
          <Arms look={look} pose={pose} back={behind} />
        </g>
      </g>
    </g>
  );
}
