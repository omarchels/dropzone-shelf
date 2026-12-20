import { AnimatePresence, motion } from 'framer-motion';
import { ArrowDownToLine } from './Icons';
import { SPRING_PHYSICS } from '../lib/motion';

interface DropOverlayProps {
  visible: boolean;
}

export function DropOverlay({ visible }: DropOverlayProps) {
  return (
    <AnimatePresence>
      {visible && (
        <motion.div
          initial={{ opacity: 0, scale: 0.96 }}
          animate={{ opacity: 1, scale: 1 }}
          exit={{ opacity: 0, scale: 0.97 }}
          transition={SPRING_PHYSICS}
          className="absolute inset-2 z-40 rounded-[22px] border-2 border-dashed border-amber-400/50 bg-[#18120B]/60 backdrop-blur-md flex flex-col items-center justify-center text-center px-6 pointer-events-none drop-ring-pulse shadow-[inset_0_0_36px_rgba(245,158,11,0.16)]"
        >
          <motion.div
            initial={{ scale: 0.8, y: 8 }}
            animate={{ scale: [1, 1.08, 1], y: [0, -4, 0] }}
            transition={{
              scale: { duration: 1.4, repeat: Infinity, ease: 'easeInOut' },
              y: { duration: 1.4, repeat: Infinity, ease: 'easeInOut' },
            }}
            className="w-14 h-14 rounded-2xl bg-amber-500/20 border border-amber-300/40 flex items-center justify-center mb-3.5 shadow-[inset_0_1px_0_rgba(253,230,138,0.32),0_0_24px_rgba(245,158,11,0.26)]"
          >
            <ArrowDownToLine className="w-6.5 h-6.5 text-amber-200" />
          </motion.div>
          <p className="text-[14.5px] font-medium text-white/95 tracking-tight">
            Отпустите, чтобы добавить
          </p>
          <p className="text-[11.5px] text-amber-100/65 mt-1">
            Файлы, папки, изображения из браузера или текст
          </p>
        </motion.div>
      )}
    </AnimatePresence>
  );
}
