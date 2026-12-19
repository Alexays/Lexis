// A screen mounted alone in a real browser, its API answered by the test server.
import { mount } from 'svelte';
import '../../src/lib/theme.css';
import { attachSpatialNavigation } from '../../src/lib/focus.ts';
import TopNav from '../../src/components/TopNav.svelte';
import LibraryScreen from '../../src/screens/LibraryScreen.svelte';

const screen = new URLSearchParams(location.search).get('screen');
if (screen === 'library') {
  mount(LibraryScreen, { target: document.body, props: { lang: 'en', kind: 'movie', onOpenTitle: () => {} } });
} else if (screen === 'bar') {
  mount(TopNav, { target: document.body, props: { lang: 'en', activeTab: 'movies', onSelectTab: () => {} } });
  document.body.insertAdjacentHTML('beforeend', '<button type="button" id="below" style="margin:400px 0 0 200px">Below</button>');
}
attachSpatialNavigation({ onBack: () => false, isPlayerOpen: () => false });
