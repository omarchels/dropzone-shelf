import { motion } from 'framer-motion';
import { Inbox, Plus } from './Icons';
import { BUTTON_HOVER, BUTTON_TAP, SPRING_PHYSICS } from '../lib/motion';

interface EmptyDropZoneProps {
  onPickFiles: () => void;
}

export function EmptyDropZone({ onPickFiles }: EmptyDropZoneProps) {
  return (
    <div className="flex-1 flex flex-col items-center justify-center px-6 text-center select-none min-h-0">
      <div className="flex-1 flex flex-col items-center justify-center">
        <motion.div
          initial={{ opacity: 0, scale: 0.9, y: 6 }}
          animate={{ opacity: 1, scale: 1, y: 0 }}
          transition={SPRING_PHYSICS}
          className="relative mb-4"
        >
          <div className="relative w-14 h-14 rounded-2xl bg-white/[0.08] border border-white/[0.15] flex items-center justify-center shadow-[inset_0_1px_0_rgba(255,255,255,0.26),0_12px_28px_rgba(0,0,0,0.22)]">
            <Inbox className="w-6.5 h-6.5 text-white/85 drop-shadow-[0_1px_3px_rgba(0,0,0,0.3)]" />
          </div>
        </motion.div>

        <h2 className="text-[15px] font-medium tracking-tight text-white/95 drop-shadow-[0_1px_3px_rgba(0,0,0,0.35)]">
          Полка готова к файлам
        </h2>
        <p className="text-[12px] text-white/60 mt-1.5 leading-relaxed max-w-[230px] drop-shadow-[0_1px_2px_rgba(0,0,0,0.3)]">
          Перетащите файлы, папки или скриншоты сюда
        </p>

        <motion.button
          type="button"
          whileHover={BUTTON_HOVER}
          whileTap={BUTTON_TAP}
          transition={SPRING_PHYSICS}
          onClick={onPickFiles}
          className="mt-6 rounded-full px-7 py-3 bg-white/[0.10] hover:bg-amber-500/25 border border-white/20 hover:border-amber-300/45 text-white hover:text-amber-50 text-[13.5px] font-medium shadow-[inset_0_1px_0_rgba(255,255,255,0.30)] hover:shadow-[inset_0_1px_0_rgba(253,230,138,0.45),0_0_24px_rgba(245,158,11,0.22)] inline-flex items-center justify-center gap-2 cursor-pointer transition-colors"
        >
          <Plus className="w-4 h-4 text-white/90 shrink-0" />
          <span>Файлы</span>
        </motion.button>
      </div>

      <p className="pb-4 text-white/50 text-xs tracking-tight drop-shadow-[0_1px_2px_rgba(0,0,0,0.4)]">
        Alt + S — скрыть / показать · Ctrl + V — вставить
      </p>
    </div>
  );
}
