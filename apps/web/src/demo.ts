import { mount } from 'svelte';
import App from './lib/App.svelte';
import { createLocalDataSource } from './lib/localDataSource';

mount(App, { target: document.body, props: { source: createLocalDataSource() } });
