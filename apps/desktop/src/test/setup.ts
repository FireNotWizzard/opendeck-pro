// Ces tests tournent sans navigateur : seule la langue de la page est lue par les modules testés.
Object.assign(globalThis, { document: { documentElement: { lang: 'fr' } } });
