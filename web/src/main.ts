import { createApp } from 'vue';
import { createPinia } from 'pinia';
import 'vuetify/styles';
import './styles/tokens.css';
import './styles/base.css';
import './styles/vuetify-overrides.css';
import './styles/auth.css';
import App from './App.vue';
import router from './router';
import { vuetify } from './plugins/vuetify';

const app = createApp(App);
app.use(createPinia());
app.use(vuetify);
app.use(router);

void router.isReady().then(() => {
  app.mount('#app');
});

