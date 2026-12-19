// A screen mounted alone in a real browser, its API answered by the test server.
import { mount } from 'svelte';
import '../../src/lib/theme.css';
import { attachSpatialNavigation } from '../../src/lib/focus.ts';
import LibraryScreen from '../../src/screens/LibraryScreen.svelte';

const screen = new URLSearchParams(location.search).get('screen');
if (screen === 'library') {
  mount(LibraryScreen, { target: document.body, props: { lang: 'en', kind: 'movie', onOpenTitle: () => {} } });
}
attachSpatialNavigation({ onBack: () => false, isPlayerOpen: () => false });
