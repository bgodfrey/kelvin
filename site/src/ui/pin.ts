export function pinViews(section: HTMLElement, stage: HTMLElement, count: number, scrub: (value: number) => void) {
  const motion = matchMedia('(prefers-reduced-motion: reduce)');
  let pending = false;
  let selected = 0;
  let target: number | null = null;
  const last = count - 1;
  const update = () => {
    pending = false;
    if (motion.matches) return;
    const travel = section.offsetHeight - stage.offsetHeight;
    if (!travel) return;
    const top = section.getBoundingClientRect().top;
    if (target !== null && Math.abs(scrollY - target) < 2) return;
    target = null;
    const step = last * Math.max(0, Math.min(1, -top / travel));
    const whole = Math.floor(step);
    const t = Math.max(0, Math.min(1, (step - whole - 0.18) / 0.64));
    selected = whole + (t >= 0.5 ? 1 : 0);
    scrub(whole + t * t * (3 - 2 * t));
  };
  const schedule = () => {
    if (!pending) {
      pending = true;
      requestAnimationFrame(update);
    }
  };
  const watch = new IntersectionObserver(([entry]) => {
    if (entry.isIntersecting) {
      window.addEventListener('scroll', schedule, { passive: true });
      schedule();
    } else {
      window.removeEventListener('scroll', schedule);
      update();
    }
  });
  watch.observe(section);
  new ResizeObserver(schedule).observe(stage);
  motion.addEventListener('change', () => {
    if (motion.matches) scrub(selected);
    else schedule();
  });
  return (index: number) => {
    selected = index;
    if (motion.matches) return;
    const travel = section.offsetHeight - stage.offsetHeight;
    if (!travel) return;
    target = scrollY + section.getBoundingClientRect().top + (index / last) * travel;
    window.scrollTo({ top: target, behavior: 'instant' });
  };
}
