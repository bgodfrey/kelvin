export function watchSections(): void {
  const sections = document.querySelectorAll('main > section');
  const links = document.querySelectorAll<HTMLAnchorElement>('.nav-links a');
  let observer: IntersectionObserver | undefined;
  const watch = () => {
    observer?.disconnect();
    const middle = Math.floor(innerHeight / 2);
    observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (!entry.isIntersecting) continue;
          const id = entry.target.id;
          const anchor = id === 'palette' || id === 'everything' ? 'views' : id;
          for (const link of links) {
            if (link.hash === '#' + anchor) link.setAttribute('aria-current', 'location');
            else link.removeAttribute('aria-current');
          }
        }
      },
      { rootMargin: `-${middle}px 0px -${innerHeight - middle - 1}px 0px` },
    );
    for (const section of sections) observer.observe(section);
  };
  watch();
  window.addEventListener('resize', watch);
}
