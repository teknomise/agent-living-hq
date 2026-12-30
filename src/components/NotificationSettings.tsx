import { useState } from 'react';
import { Bell, BellOff, Volume2, VolumeX } from 'lucide-react';

export interface NotifySettings {
  enabled: boolean;
  muted: boolean;
}

export function notificationPermission(): 'default' | 'granted' | 'denied' | 'unsupported' {
  return typeof Notification === 'undefined' ? 'unsupported' : Notification.permission;
}

interface Props {
  settings: NotifySettings;
  onChange: (next: NotifySettings) => void;
}

/** The browser is asked for permission only when the user presses the button (E05.04). */
export function NotificationSettings({ settings, onChange }: Props) {
  const [permission, setPermission] = useState(notificationPermission);
  const on = settings.enabled && permission === 'granted';
  const button =
    'inline-flex items-center gap-1.5 rounded-md border border-hq-gunmetal/70 px-2 py-1.5 text-[11.5px] font-medium text-hq-platinum hover:bg-hq-steel cursor-pointer disabled:opacity-50 disabled:cursor-default';

  const toggle = async () => {
    if (on) return onChange({ ...settings, enabled: false });
    const next = permission === 'default' ? await Notification.requestPermission() : permission;
    setPermission(next);
    if (next === 'granted') onChange({ ...settings, enabled: true });
  };

  return (
    <div className="px-3 pb-3 space-y-1.5" aria-label="Pengaturan notifikasi">
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          className={button}
          aria-pressed={on}
          disabled={permission === 'unsupported' || permission === 'denied'}
          onClick={() => void toggle()}
        >
          {on ? <Bell className="w-3.5 h-3.5" /> : <BellOff className="w-3.5 h-3.5" />}
          {on ? 'Notifikasi aktif' : 'Aktifkan notifikasi'}
        </button>
        <button
          type="button"
          className={button}
          aria-pressed={!settings.muted}
          disabled={!on}
          onClick={() => onChange({ ...settings, muted: !settings.muted })}
        >
          {settings.muted ? <VolumeX className="w-3.5 h-3.5" /> : <Volume2 className="w-3.5 h-3.5" />}
          {settings.muted ? 'Suara mati' : 'Suara hidup'}
        </button>
      </div>
      {permission === 'denied' && (
        <p className="text-[11px] text-hq-muted">Notifikasi diblokir di pengaturan browser.</p>
      )}
      {permission === 'unsupported' && (
        <p className="text-[11px] text-hq-muted">Browser ini tidak mendukung notifikasi.</p>
      )}
    </div>
  );
}
