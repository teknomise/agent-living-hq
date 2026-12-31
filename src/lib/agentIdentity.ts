// E05 batch 2.1: who an agent looks like and what it is called. Both come from facts that do not
// change: the session id, and the number the server gives the session.
import type { AgentProfileInfo } from './api';

export type Hair = 'short' | 'bob' | 'bun' | 'curly' | 'spiky' | 'ponytail' | 'long' | 'crop';
export type Outfit = 'hoodie' | 'shirt' | 'vest' | 'jacket' | 'sweater' | 'tee' | 'cardigan' | 'overall';
export type Accessory = 'glasses' | 'headset' | 'cap' | 'beanie' | 'scarf' | 'bow' | 'lanyard' | 'none';

export interface Preset {
  hair: Hair;
  outfit: Outfit;
  accessory: Accessory;
  /** Width and height of the body against the usual one. */
  build: { w: number; h: number };
  /** Colours the outfit may have; all look right with this preset. */
  tops: string[];
  legs: string;
}

export const PRESETS: Preset[] = [
  { hair: 'short', outfit: 'hoodie', accessory: 'headset', build: { w: 1, h: 1 }, tops: ['#3b6fb6', '#2f8f83', '#7a5ab5'], legs: '#2b3648' },
  { hair: 'bob', outfit: 'cardigan', accessory: 'glasses', build: { w: 0.94, h: 0.95 }, tops: ['#c2556b', '#b9772f', '#4f8a5b'], legs: '#3a3f5c' },
  { hair: 'curly', outfit: 'sweater', accessory: 'none', build: { w: 1.1, h: 0.98 }, tops: ['#d19a35', '#c0533f', '#3f7f9f'], legs: '#33312f' },
  { hair: 'bun', outfit: 'shirt', accessory: 'lanyard', build: { w: 0.92, h: 1.05 }, tops: ['#d8dee8', '#bcd5ee', '#e8d9c4'], legs: '#27303f' },
  { hair: 'spiky', outfit: 'jacket', accessory: 'none', build: { w: 1.06, h: 1.04 }, tops: ['#465061', '#7b3f46', '#35624f'], legs: '#1f2836' },
  { hair: 'ponytail', outfit: 'tee', accessory: 'cap', build: { w: 0.96, h: 1 }, tops: ['#e0713d', '#2f9c8c', '#a04f97'], legs: '#38465e' },
  { hair: 'long', outfit: 'vest', accessory: 'bow', build: { w: 0.95, h: 0.97 }, tops: ['#5b4b8a', '#2e6d77', '#8c4a5e'], legs: '#2c2f45' },
  { hair: 'crop', outfit: 'overall', accessory: 'beanie', build: { w: 1.08, h: 0.94 }, tops: ['#4a78a8', '#6c7f3f', '#8a5a3c'], legs: '#31455f' },
];

/** Natural skin tones only. */
export const SKIN_TONES = ['#f3cdaa', '#e6b38a', '#c98d62', '#a46c48', '#7e5138'];
const HAIR_TONES = ['#1d1a19', '#3b2a20', '#6b4429', '#9a6a36', '#4a4a52'];

export interface Look extends Preset {
  preset: number;
  top: string;
  skin: string;
  hairColor: string;
}

function hash(text: string, salt: number): number {
  let h = 2166136261 ^ salt;
  for (let i = 0; i < text.length; i += 1) h = Math.imul(h ^ text.charCodeAt(i), 16777619);
  h ^= h >>> 15;
  return (Math.imul(h, 2246822519) >>> 0) % 1000003;
}

export function lookOf(sessionId: string): Look {
  const preset = hash(sessionId, 1) % PRESETS.length;
  const p = PRESETS[preset];
  return {
    ...p,
    preset,
    top: p.tops[hash(sessionId, 2) % p.tops.length],
    skin: SKIN_TONES[hash(sessionId, 3) % SKIN_TONES.length],
    hairColor: HAIR_TONES[hash(sessionId, 4) % HAIR_TONES.length],
  };
}

/**
 * "OpenCode 07", or the alias when somebody chose one (the profile made at installation carries the
 * account name, which is no alias). Without a number yet, the short tag keeps two apart.
 */
export function agentName(
  ordinal: number | undefined,
  tag: string,
  profile: Pick<AgentProfileInfo, 'principal' | 'display_name' | 'provenance'> | null | undefined,
): string {
  const chosen =
    profile && profile.provenance !== 'initial-provisioning' && profile.display_name !== profile.principal
      ? profile.display_name.trim()
      : '';
  return `${chosen || 'OpenCode'} ${ordinal ? String(ordinal).padStart(2, '0') : tag}`;
}
