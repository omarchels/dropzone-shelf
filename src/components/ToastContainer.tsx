import { AnimatePresence, motion } from 'framer-motion';
import { SPRING_PHYSICS } from '../lib/motion';
import type { ToastItem } from '../types/shelf';

interface ToastContainerProps {
  toasts: ToastItem[];
}

export function ToastContainer({ toasts }: ToastContainerProps) {
  return (
    <div className="absolute bottom-[108px] inset-x-3.5 z-30 flex flex-col gap-1.5 pointer-events-none">
      <AnimatePresence initial={false}>
        {toasts.map((toast) => {
          const tone =
            toast.kind === 'error'
              ? 'bg-[#2b1014]/92 border-rose-400/45 text-rose-100 shadow-[0_10px_24px_-8px_rgba(244,63,94,0.35)]'
              : toast.kind === 'success'
                ? 'bg-[#21170b]/92 border-amber-300/40 text-amber-50 shadow-[0_10px_24px_-8px_rgba(245,158,11,0.28)]'
                : 'bg-[#18120b]/90 border-white/15 text-white/90 shadow-[0_10px_24px_-8px_rgba(0,0,0,0.55)]';

          return (
            <motion.div
              key={toast.id}
              layout
              initial={{ opacity: 0, y: 12, scale: 0.94, filter: 'blur(6px)' }}
              animate={{ opacity: 1, y: 0, scale: 1, filter: 'blur(0px)' }}
              exit={{ opacity: 0, y: 8, scale: 0.94, filter: 'blur(4px)', transition: { duration: 0.16 } }}
              transition={SPRING_PHYSICS}
              className={`px-3 py-1.5 rounded-xl border text-[11.5px] font-medium backdrop-blur-md ${tone}`}
            >
              {toast.message}
            </motion.div>
          );
        })}
      </AnimatePresence>
    </div>
  );
}
