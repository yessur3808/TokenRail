(() => {
  const video = document.querySelector('video');
  const start = document.querySelector('[data-time="' + Number(location.hash.slice(3)) + '"]');
  if (location.hash.startsWith('#t=') && start) video.currentTime = Number(start.dataset.time);
  for (const link of document.querySelectorAll('[data-time]')) {
    link.addEventListener('click', event => {
      if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      video.currentTime = Number(link.dataset.time);
      video.play().catch(() => {});
      video.scrollIntoView({block: 'center'});
    });
  }
})();
