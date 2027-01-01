// The head and shoulders of the character that stands for this session in the Office.
import { lookOf } from '../lib/agentIdentity';
import { AgentSprite } from './AgentSprite';

export function AgentAvatar({ sessionId, size = 32 }: { sessionId: string; size?: number }) {
  return (
    <svg
      aria-hidden="true"
      data-avatar={sessionId}
      width={size}
      height={size}
      viewBox="-17 -68 34 34"
      className="shrink-0 rounded-lg bg-[#132334] border border-hq-gunmetal/65"
    >
      <AgentSprite look={lookOf(sessionId)} pose="sit" />
    </svg>
  );
}
