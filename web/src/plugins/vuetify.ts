import { createVuetify } from 'vuetify';
import { aliases, mdi } from 'vuetify/iconsets/mdi-svg';

export const vuetify = createVuetify({
  theme: {
    defaultTheme: 'light',
    themes: {
      light: {
        dark: false,
        colors: {
          background: '#f6f7f8', surface: '#ffffff', primary: '#2e8b7a',
          secondary: '#5c6672', error: '#c6453b', info: '#3d6f9e', success: '#2f7d4f', warning: '#a86a16',
          'on-primary': '#ffffff', 'on-surface': '#1b2229', 'on-background': '#1b2229', 'on-error': '#ffffff',
          'primary-darken-1': '#246e61',
        },
      },
      dark: {
        dark: true,
        colors: {
          background: '#0f1114', surface: '#171a1f', primary: '#63c2b0',
          secondary: '#a6b0bc', error: '#ef8b82', info: '#8bb5dc', success: '#79c99f', warning: '#e2b063',
          'on-primary': '#06211d', 'on-surface': '#e7ebef', 'on-background': '#e7ebef', 'on-error': '#2a0d0b',
          'primary-darken-1': '#7bd0bf',
        },
      },
    },
  },
  icons: { defaultSet: 'mdi', aliases, sets: { mdi } },
  defaults: {
    VDialog: { transition: 'dialog-fade', persistent: false },
    VMenu: { transition: 'menu-fade', offset: [0, 6] },
    VTooltip: { openDelay: 450, location: 'top', transition: 'tooltip-fade' },
    VSnackbar: { location: 'bottom center' },
    VNavigationDrawer: { transition: 'drawer-fade' },
  },
});

