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
import { i18n } from './i18n';

const app = createApp(App);
app.use(createPinia());
app.use(vuetify);
app.use(router);
app.use(i18n);

void router.isReady().then(() => {
  app.mount('#app');
});
