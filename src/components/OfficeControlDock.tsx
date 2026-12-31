import { useState, useRef, useEffect, useCallback } from 'react';
import {
  Building2,
  ChevronDown,
  Search,
  ZoomIn,
  ZoomOut,
  Maximize2,
  Tag,
  MoreHorizontal,
  Check,
  MapPin,
} from 'lucide-react';
import { FloorId, RoomDefinition, RoomId } from '../types/agentHq';
import { PrecisionCorners } from './ui/IndustrialPrimitives';
import { formatRoomLabel, resolveDockTier } from '../lib/dock';

export type { DockTier } from '../lib/dock';

interface OfficeControlDockProps {
  containerWidth: number;
  activeFloor: FloorId;
  onChangeFloor: (floor: FloorId) => void;
  selectedRoom: RoomId;
  quickJumpRooms: RoomDefinition[];
  allRooms: RoomDefinition[];
  roomSessionCounts: Partial<Record<RoomId, number>>;
  onSelectRoom: (roomId: RoomId) => void;
  zoom: number;
  onZoomIn: () => void;
  onZoomOut: () => void;
  onResetView: () => void;
  showLabels: boolean;
  onToggleLabels: () => void;
  roomSearchOpen: boolean;
  onToggleRoomSearch: () => void;
  onCloseRoomSearch: () => void;
}

type DockMenuId = 'scope' | 'room' | 'more';

const FLOOR_OPTIONS: { id: FloorId; label: string; shortLabel: string; hint: string }[] = [
  { id: 'all', label: 'Full Office', shortLabel: 'All', hint: 'All floors' },
  { id: 'F3', label: 'Floor 3', shortLabel: 'F3', hint: 'Command & Planning' },
  { id: 'F2', label: 'Floor 2', shortLabel: 'F2', hint: 'Development & Research' },
  { id: 'F1', label: 'Floor 1', shortLabel: 'F1', hint: 'Operations & Waiting' },
];

export function OfficeControlDock({
  containerWidth,
  activeFloor,
  onChangeFloor,
  selectedRoom,
  quickJumpRooms,
  allRooms,
  roomSessionCounts,
  onSelectRoom,
  zoom,
  onZoomIn,
  onZoomOut,
  onResetView,
  showLabels,
  onToggleLabels,
  roomSearchOpen,
  onToggleRoomSearch,
  onCloseRoomSearch,
}: OfficeControlDockProps) {
  const [openMenu, setOpenMenu] = useState<DockMenuId | null>(null);
  const dockRef = useRef<HTMLDivElement>(null);
  const menuPanelRef = useRef<HTMLDivElement>(null);

  const tier = resolveDockTier(containerWidth);
  const isUltraNarrow = containerWidth > 0 && containerWidth < 430;
  const showCompactCameraIconsOnly = tier === 'compact' && containerWidth < 640;

  const closeMenus = useCallback(() => {
    setOpenMenu(null);
  }, []);

  useEffect(() => {
    const handleOutsideClick = (e: MouseEvent) => {
      if (dockRef.current && !dockRef.current.contains(e.target as Node)) {
        closeMenus();
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        closeMenus();
        if (roomSearchOpen) {
          onCloseRoomSearch();
        }
      }
    };
    document.addEventListener('mousedown', handleOutsideClick);
    document.addEventListener('keydown', handleKeyDown);
    return () => {
      document.removeEventListener('mousedown', handleOutsideClick);
      document.removeEventListener('keydown', handleKeyDown);
    };
  }, [closeMenus, roomSearchOpen, onCloseRoomSearch]);

  const handlePopoverKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const container = menuPanelRef.current;
    if (!container) return;
    const items = Array.from(
      container.querySelectorAll<HTMLButtonElement>('button[role="menuitem"], button[role="menuitemcheckbox"]')
    );
    if (items.length === 0) return;
    const currentIdx = items.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      items[(currentIdx + 1) % items.length]?.focus();
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      items[(currentIdx - 1 + items.length) % items.length]?.focus();
    } else if (e.key === 'Home') {
      e.preventDefault();
      items[0]?.focus();
    } else if (e.key === 'End') {
      e.preventDefault();
      items[items.length - 1]?.focus();
    }
  };

  const toggleMenu = (menu: DockMenuId) => {
    if (roomSearchOpen) onCloseRoomSearch();
    setOpenMenu((prev) => (prev === menu ? null : menu));
  };

  const activeFloorMeta =
    FLOOR_OPTIONS.find((f) => f.id === activeFloor) ?? FLOOR_OPTIONS[0];
  const activeRoomMeta = allRooms.find((r) => r.id === selectedRoom);
  const selectedRoomDisplay =
    activeRoomMeta?.shortLabel ?? (activeRoomMeta ? formatRoomLabel(activeRoomMeta.label) : 'Room');

  const secondaryRooms = allRooms.filter(
    (r) => !quickJumpRooms.some((q) => q.id === r.id)
  );

  const segmentBtnIdle =
    'text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/65 border-transparent';
  const segmentBtnActiveGold =
    'bg-gradient-to-b from-[#2A2416] to-[#1A160E] text-hq-gold-primary border-hq-gold-warm/80 shadow-[inset_0_1px_0_rgba(255,200,61,0.14)]';
  const segmentBtnActiveSteel =
    'bg-hq-steel text-hq-gold-primary border-hq-gold-warm/60 shadow-[inset_0_1px_0_rgba(213,223,229,0.1)]';

  return (
    <div
      ref={dockRef}
      data-dock-tier={tier}
      className="relative z-30 h-12 px-2 sm:px-3 border-t border-hq-gunmetal/55 bg-hq-deep/95 flex items-center justify-between gap-1.5 sm:gap-2 shrink-0 flex-nowrap select-none"
    >
      {/* Subtle top metallic hairline */}
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 top-0 h-[1px] bg-gradient-to-r from-transparent via-hq-gold-warm/22 to-transparent"
      />

      {/* LEFT CLUSTER: Group A (View Scope) + Group B (Room Navigation) */}
      <div className="flex items-center gap-1.5 sm:gap-2 min-w-0 shrink-0">
        {/* GROUP A — View Scope */}
        {tier === 'expanded' || tier === 'compact-rooms' ? (
          <div
            role="group"
            aria-label="View scope"
            className="flex items-center gap-0.5 hq-surface-recessed p-1 rounded-lg border border-hq-gunmetal/55 shrink-0"
          >
            {FLOOR_OPTIONS.map((fl) => {
              const isSelected = activeFloor === fl.id;
              return (
                <button
                  key={fl.id}
                  type="button"
                  onClick={() => onChangeFloor(fl.id)}
                  aria-pressed={isSelected}
                  className={`flex items-center gap-1.5 px-2.5 h-7 rounded-md text-[12px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
                    isSelected ? segmentBtnActiveGold : segmentBtnIdle
                  }`}
                >
                  {fl.id === 'all' && <Building2 className="w-3.5 h-3.5 shrink-0" />}
                  <span>{fl.label}</span>
                </button>
              );
            })}
          </div>
        ) : (
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => toggleMenu('scope')}
              aria-expanded={openMenu === 'scope'}
              aria-haspopup="menu"
              aria-label={`${isUltraNarrow ? activeFloorMeta.shortLabel : activeFloorMeta.label}, view scope ${activeFloorMeta.label}`}
              title={`View scope (${activeFloorMeta.label})`}
              className={`flex items-center gap-1.5 h-8 px-2.5 rounded-lg text-[12px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
                openMenu === 'scope' || activeFloor !== 'all'
                  ? segmentBtnActiveGold
                  : 'hq-surface-recessed border-hq-gunmetal/65 text-hq-platinum hover:border-hq-muted/70'
              }`}
            >
              <Building2 className="w-3.5 h-3.5 text-hq-gold-warm shrink-0" />
              <span>{isUltraNarrow ? activeFloorMeta.shortLabel : activeFloorMeta.label}</span>
              <ChevronDown
                className={`w-3.5 h-3.5 text-hq-muted transition-transform duration-150 shrink-0 ${
                  openMenu === 'scope' ? 'rotate-180' : ''
                }`}
              />
            </button>

            {openMenu === 'scope' && (
              <div
                ref={menuPanelRef}
                role="menu"
                aria-label="Floor scope options"
                onKeyDown={handlePopoverKeyDown}
                className="hq-popover-enter absolute left-0 bottom-full mb-2 w-56 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_-16px_42px_rgba(0,0,0,0.82)] py-1.5 z-50 overflow-hidden"
              >
                <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />
                <div className="px-3 py-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  View Scope
                </div>
                {FLOOR_OPTIONS.map((fl) => {
                  const isSelected = activeFloor === fl.id;
                  return (
                    <button
                      key={fl.id}
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        onChangeFloor(fl.id);
                        closeMenus();
                      }}
                      className={`w-full px-3 py-2 text-left text-[12.5px] flex items-center justify-between gap-2 cursor-pointer transition-colors ${
                        isSelected
                          ? 'bg-hq-elevated/90 text-hq-gold-primary'
                          : 'text-hq-platinum hover:bg-hq-steel'
                      }`}
                    >
                      <span className="flex flex-col">
                        <span className="font-medium leading-tight">{fl.label}</span>
                        <span className="text-[10.5px] text-hq-muted">{fl.hint}</span>
                      </span>
                      {isSelected && <Check className="w-3.5 h-3.5 text-hq-gold-primary shrink-0" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* GROUP B — Room Navigation */}
        {tier === 'expanded' ? (
          <div
            role="group"
            aria-label="Room navigation"
            className="flex items-center gap-0.5 hq-surface-recessed p-1 rounded-lg border border-hq-gunmetal/55 shrink-0"
          >
            {quickJumpRooms.map((room) => {
              const isSelected = selectedRoom === room.id;
              return (
                <button
                  key={room.id}
                  type="button"
                  onClick={() => onSelectRoom(room.id)}
                  aria-pressed={isSelected}
                  className={`px-2.5 h-7 rounded-md text-[12px] font-medium transition-all duration-150 whitespace-nowrap shrink-0 cursor-pointer border active:scale-[0.98] ${
                    isSelected ? segmentBtnActiveSteel : segmentBtnIdle
                  }`}
                >
                  {room.shortLabel ?? room.label}
                </button>
              );
            })}
          </div>
        ) : (
          <div className="relative min-w-0">
            <button
              type="button"
              onClick={() => toggleMenu('room')}
              aria-expanded={openMenu === 'room'}
              aria-haspopup="menu"
              aria-label={`Room navigation: ${selectedRoomDisplay}`}
              title={`Active room: ${activeRoomMeta?.label ?? selectedRoomDisplay}`}
              className={`flex items-center gap-1.5 h-8 rounded-lg text-[12px] font-medium transition-all duration-150 whitespace-nowrap cursor-pointer border active:scale-[0.98] ${
                isUltraNarrow ? 'max-w-[104px] px-2' : 'max-w-[155px] px-2.5'
              } ${
                openMenu === 'room'
                  ? segmentBtnActiveSteel
                  : 'hq-surface-recessed border-hq-gunmetal/65 text-hq-platinum hover:border-hq-muted/70'
              }`}
            >
              {!isUltraNarrow && (
                <MapPin className="w-3.5 h-3.5 text-hq-gold-warm shrink-0" />
              )}
              <span className="truncate">{selectedRoomDisplay}</span>
              <ChevronDown
                className={`w-3.5 h-3.5 text-hq-muted transition-transform duration-150 shrink-0 ${
                  openMenu === 'room' ? 'rotate-180' : ''
                }`}
              />
            </button>

            {openMenu === 'room' && (
              <div
                ref={menuPanelRef}
                role="menu"
                aria-label="Room destinations"
                onKeyDown={handlePopoverKeyDown}
                className="hq-popover-enter absolute left-0 bottom-full mb-2 w-64 max-w-[calc(100vw-1rem)] max-h-[min(360px,calc(100vh-110px))] overflow-y-auto rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_-16px_42px_rgba(0,0,0,0.82)] py-1.5 z-50"
              >
                <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />
                <div className="px-3 py-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  Room Navigation
                </div>
                {quickJumpRooms.map((room) => {
                  const isSelected = selectedRoom === room.id;
                  const count = roomSessionCounts[room.id] ?? 0;
                  return (
                    <button
                      key={room.id}
                      type="button"
                      role="menuitem"
                      onClick={() => {
                        onSelectRoom(room.id);
                        closeMenus();
                      }}
                      className={`w-full px-3 py-1.5 text-left text-[12px] flex items-center justify-between gap-2 cursor-pointer transition-colors ${
                        isSelected
                          ? 'bg-hq-elevated/95 text-hq-gold-primary'
                          : 'text-hq-platinum hover:bg-hq-steel'
                      }`}
                    >
                      <span className="flex items-center gap-2 min-w-0">
                        <span className="truncate font-medium">
                          {room.shortLabel ?? room.label}
                        </span>
                        <span className="text-[10px] font-mono text-hq-muted shrink-0">
                          {room.floor}
                        </span>
                      </span>
                      <span className="flex items-center gap-2 shrink-0">
                        {count > 0 && (
                          <span className="text-[10.5px] font-mono text-hq-green tabular-nums">
                            {count} active
                          </span>
                        )}
                        {isSelected && <Check className="w-3.5 h-3.5 text-hq-gold-primary" />}
                      </span>
                    </button>
                  );
                })}

                {secondaryRooms.length > 0 && (
                  <>
                    <div className="my-1 border-t border-hq-gunmetal/45" />
                    <div className="px-3 py-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                      Facility Spaces
                    </div>
                    {secondaryRooms.map((room) => {
                      const isSelected = selectedRoom === room.id;
                      const formatted = formatRoomLabel(room.label);
                      return (
                        <button
                          key={room.id}
                          type="button"
                          role="menuitem"
                          onClick={() => {
                            onSelectRoom(room.id);
                            closeMenus();
                          }}
                          className={`w-full px-3 py-1.5 text-left text-[12px] flex items-center justify-between gap-2 cursor-pointer transition-colors ${
                            isSelected
                              ? 'bg-hq-elevated/95 text-hq-gold-primary'
                              : 'text-hq-platinum hover:bg-hq-steel'
                          }`}
                        >
                          <span className="flex items-center gap-2 min-w-0">
                            <span className="truncate">{formatted}</span>
                            <span className="text-[10px] font-mono text-hq-muted shrink-0">
                              {room.floor}
                            </span>
                          </span>
                          {isSelected && <Check className="w-3.5 h-3.5 text-hq-gold-primary shrink-0" />}
                        </button>
                      );
                    })}
                  </>
                )}
              </div>
            )}
          </div>
        )}
      </div>

      {/* RIGHT CLUSTER: Group C — Camera & View Controls */}
      <div
        role="group"
        aria-label="Camera controls"
        className="relative flex items-center gap-1 hq-surface-recessed p-1 rounded-lg border border-hq-gunmetal/55 shrink-0"
      >
        {tier !== 'narrow' && (
          <button
            type="button"
            onClick={() => {
              closeMenus();
              onToggleRoomSearch();
            }}
            aria-label="Search rooms"
            aria-expanded={roomSearchOpen}
            title="Search rooms"
            className={`w-7 h-7 flex items-center justify-center rounded-md transition-colors cursor-pointer shrink-0 ${
              roomSearchOpen
                ? 'bg-hq-elevated text-hq-gold-primary'
                : 'text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/50'
            }`}
          >
            <Search className="w-3.5 h-3.5" />
          </button>
        )}

        <button
          type="button"
          onClick={onZoomOut}
          aria-label="Zoom out"
          title="Zoom out (-)"
          className="w-7 h-7 flex items-center justify-center rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/50 transition-colors cursor-pointer shrink-0"
        >
          <ZoomOut className="w-3.5 h-3.5" />
        </button>

        <span
          aria-label={`Current zoom ${zoom} percent`}
          className="px-1 text-[11.5px] font-mono text-hq-platinum tabular-nums whitespace-nowrap shrink-0"
        >
          {zoom}%
        </span>

        <button
          type="button"
          onClick={onZoomIn}
          aria-label="Zoom in"
          title="Zoom in (+)"
          className="w-7 h-7 flex items-center justify-center rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/50 transition-colors cursor-pointer shrink-0"
        >
          <ZoomIn className="w-3.5 h-3.5" />
        </button>

        {tier !== 'narrow' ? (
          <>
            <button
              type="button"
              onClick={onResetView}
              aria-label="Reset zoom and fit view"
              title="Reset zoom & fit office view"
              className="w-7 h-7 flex items-center justify-center rounded-md text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/50 transition-colors cursor-pointer shrink-0"
            >
              <Maximize2 className="w-3.5 h-3.5" />
            </button>

            <button
              type="button"
              onClick={onToggleLabels}
              aria-pressed={showLabels}
              aria-label={`Labels (${showLabels ? 'Visible' : 'Hidden'})`}
              title="Toggle room and agent labels"
              className={`flex items-center gap-1 h-7 ${
                showCompactCameraIconsOnly ? 'px-2' : 'px-2.5'
              } rounded-md text-[12px] font-medium transition-colors cursor-pointer border whitespace-nowrap shrink-0 ${
                showLabels
                  ? 'bg-hq-steel text-hq-platinum border-hq-gunmetal/80'
                  : 'text-hq-muted hover:text-hq-platinum border-transparent'
              }`}
            >
              <Tag className="w-3 h-3 shrink-0" />
              {!showCompactCameraIconsOnly && <span>Labels</span>}
            </button>
          </>
        ) : (
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => toggleMenu('more')}
              aria-expanded={openMenu === 'more'}
              aria-haspopup="menu"
              aria-label="More camera and room controls"
              title="More camera controls"
              className={`w-7 h-7 flex items-center justify-center rounded-md transition-colors cursor-pointer shrink-0 ${
                openMenu === 'more' || roomSearchOpen
                  ? 'bg-hq-elevated text-hq-gold-primary'
                  : 'text-hq-muted hover:text-hq-platinum hover:bg-hq-steel/50'
              }`}
            >
              <MoreHorizontal className="w-3.5 h-3.5" />
            </button>

            {openMenu === 'more' && (
              <div
                ref={menuPanelRef}
                role="menu"
                aria-label="Additional camera controls"
                onKeyDown={handlePopoverKeyDown}
                className="hq-popover-enter absolute right-0 bottom-full mb-2 w-56 max-w-[calc(100vw-1rem)] rounded-xl hq-surface-panel backdrop-blur-md border border-hq-gunmetal/85 shadow-[0_-16px_42px_rgba(0,0,0,0.82)] py-1.5 z-50 overflow-hidden"
              >
                <PrecisionCorners colorClass="border-hq-gold-warm/75" sizeClass="w-2.5 h-2.5" />
                <div className="px-3 py-1 text-[10px] font-mono uppercase tracking-wider text-hq-muted">
                  Camera & View
                </div>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    closeMenus();
                    onToggleRoomSearch();
                  }}
                  className="w-full px-3 py-2 text-left text-[12px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between gap-2 cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Search className="w-3.5 h-3.5 text-hq-muted" />
                    <span>Search rooms</span>
                  </span>
                </button>
                <button
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    onResetView();
                    closeMenus();
                  }}
                  className="w-full px-3 py-2 text-left text-[12px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between gap-2 cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Maximize2 className="w-3.5 h-3.5 text-hq-muted" />
                    <span>Reset zoom & fit view</span>
                  </span>
                  <span className="font-mono text-[10.5px] text-hq-muted">100%</span>
                </button>
                <button
                  type="button"
                  role="menuitemcheckbox"
                  aria-checked={showLabels}
                  onClick={() => {
                    onToggleLabels();
                    closeMenus();
                  }}
                  className="w-full px-3 py-2 text-left text-[12px] text-hq-platinum hover:bg-hq-steel flex items-center justify-between gap-2 cursor-pointer"
                >
                  <span className="flex items-center gap-2">
                    <Tag className="w-3.5 h-3.5 text-hq-gold-warm" />
                    <span>Labels</span>
                  </span>
                  <span className="font-mono text-[10.5px] text-hq-gold-warm">
                    {showLabels ? 'Visible' : 'Hidden'}
                  </span>
                </button>
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
