import { motion } from 'framer-motion';
import { Pin, PinOff, QrCode, Trash2, X } from './Icons';
import { BUTTON_HOVER, BUTTON_TAP, ICON_BUTTON_HOVER, ICON_BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';

interface ShelfHeaderProps {
  itemCount: number;
  pinned: boolean;
  localDropRunning: boolean;
  onTogglePin: () => void;
  onOpenLocalDrop: () => void;
  onClear: () => void;
  onHide: () => void;
}

export function ShelfHeader({
  itemCount,
  pinned,
  localDropRunning,
  onTogglePin,
  onOpenLocalDrop,
  onClear,
  onHide,
}: ShelfHeaderProps) {
  return (
    <header
      data-tauri-drag-region
      className="flex items-center justify-between px-3.5 py-2.5 border-b border-white/10 bg-transparent select-none shrink-0"
    >
      <div data-tauri-drag-region className="flex items-center gap-2 min-w-0">
        <div
          data-tauri-drag-region
          className="w-6.5 h-6.5 rounded-lg bg-white/[0.08] border border-white/[0.15] flex items-center justify-center shadow-[inset_0_1px_0_rgba(255,255,255,0.22)]"
        >
          <span
            data-tauri-drag-region
            className="w-2.5 h-2.5 rounded-[2px] border-b-2 border-x-2 border-white/90"
          />
        </div>
        <span
          data-tauri-drag-region
          className="text-[13.5px] font-semibold tracking-tight text-white/95 drop-shadow-[0_1px_2px_rgba(0,0,0,0.35)] truncate"
        >
          DropZone
        </span>
        {itemCount > 0 && (
          <motion.span
            key={itemCount}
            initial={{ scale: 0.75, opacity: 0 }}
            animate={{ scale: 1, opacity: 1 }}
            transition={SPRING_PHYSICS}
            data-tauri-drag-region
            className="px-1.5 py-[1px] text-[10px] font-semibold rounded-full bg-white/[0.10] border border-white/15 text-white/90 tabular-nums"
          >
            {itemCount}
          </motion.span>
        )}
      </div>

      <div className="flex items-center gap-1" data-tauri-drag-region="false">
        <motion.button
          type="button"
          whileHover={ICON_BUTTON_HOVER}
          whileTap={ICON_BUTTON_TAP}
          transition={SPRING_PHYSICS}
          onClick={onTogglePin}
          title={pinned ? 'Открепить полку' : 'Закрепить полку'}
          className={`p-1.5 rounded-lg transition-colors cursor-pointer ${
            pinned
              ? 'bg-amber-500/22 text-amber-200 border border-amber-300/35 shadow-[inset_0_1px_0_rgba(253,230,138,0.22)]'
              : 'text-white/60 hover:text-amber-200 hover:bg-amber-500/15 border border-transparent'
          }`}
        >
          {pinned ? <Pin className="w-3.5 h-3.5" /> : <PinOff className="w-3.5 h-3.5" />}
        </motion.button>

        <motion.button
          type="button"
          whileHover={BUTTON_HOVER}
          whileTap={BUTTON_TAP}
          transition={SPRING_PHYSICS}
          onClick={onOpenLocalDrop}
          title="Обмен с телефоном по QR-коду (Local Drop)"
          className={`group flex items-center gap-1.5 px-2.5 py-1 rounded-full text-[11px] font-medium border transition-colors cursor-pointer ${
            localDropRunning
              ? 'bg-amber-500/24 text-amber-50 border-amber-300/45 shadow-[inset_0_1px_0_rgba(253,230,138,0.32),0_0_14px_rgba(245,158,11,0.18)] hover:bg-amber-500/32'
              : 'bg-white/[0.08] hover:bg-amber-500/20 border-white/[0.14] hover:border-amber-300/40 text-white/90 hover:text-amber-50 shadow-[inset_0_1px_0_rgba(255,255,255,0.16)]'
          }`}
        >
          {localDropRunning ? (
            <span className="w-1.5 h-1.5 rounded-full bg-amber-300 animate-pulse" />
          ) : (
            <QrCode className="w-3.5 h-3.5 text-white/80 group-hover:text-amber-300 transition-colors" />
          )}
          <span>На телефон</span>
        </motion.button>

        <motion.button
          type="button"
          whileHover={itemCount > 0 ? ICON_BUTTON_HOVER : undefined}
          whileTap={itemCount > 0 ? ICON_BUTTON_TAP : undefined}
          transition={SPRING_PHYSICS}
          onClick={onClear}
          disabled={itemCount === 0}
          title="Очистить полку"
          className="p-1.5 rounded-lg text-white/55 hover:text-rose-200 hover:bg-rose-500/20 disabled:opacity-28 disabled:pointer-events-none transition-colors cursor-pointer"
        >
          <Trash2 className="w-3.5 h-3.5" />
        </motion.button>

        <motion.button
          type="button"
          whileHover={ICON_BUTTON_HOVER}
          whileTap={ICON_BUTTON_TAP}
          transition={SPRING_PHYSICS}
          onClick={onHide}
          title="Скрыть полку (Alt + S)"
          className="p-1.5 rounded-lg text-white/55 hover:text-white hover:bg-white/[0.08] transition-colors cursor-pointer"
        >
          <X className="w-3.5 h-3.5" />
        </motion.button>
      </div>
    </header>
  );
}
