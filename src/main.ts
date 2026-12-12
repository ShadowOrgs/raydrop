import './app.postcss';

if (new URLSearchParams(window.location.search).get('remote-host-engine') === '1') {
  void import('./lib/stores/remote_desktop')
    .then(({ startRemoteHostEngine }) => startRemoteHostEngine())
    .catch((error) => console.error('Could not start the Remote Desktop host.', error));
} else {
  void import('./App.svelte').then(({ default: App }) => {
    new App({ target: document.getElementById('app')! });
  });
}

