// Loaded with defer; the SDK is fetched asynchronously and never blocks the UI.
(function () {
    var config = document.currentScript.dataset;
    var useProxy = window.location.hostname === "pgsandbox.dev" && config.apiHost === "https://us.i.posthog.com";
    var proxyHost = "https://e.pgsandbox.dev";
    var sdk = document.createElement('script');
    sdk.src = useProxy ? proxyHost + '/static/array.js' : config.sdkUrl;
    sdk.async = true;
    sdk.onload = function () {
        if (!window.posthog) return;
        window.posthog.init(config.projectToken, {
            api_host: useProxy ? proxyHost : config.apiHost,
            ui_host: useProxy ? 'https://us.posthog.com' : undefined,
            person_profiles: 'identified_only',
            capture_pageview: false,
            capture_pageleave: config.webAnalytics === 'true',
            autocapture: false,
            capture_exceptions: false,
            capture_performance: config.webAnalytics === 'true' ? { web_vitals: true } : false,
            disable_session_recording: true,
            disable_surveys: true,
            enable_heatmaps: false,
            advanced_disable_feature_flags: true,
            before_send: function (event) {
                if (!event || !event.properties) return event;
                var props = event.properties;
                [props, props.$set, props.$set_once].forEach(function (group) {
                    if (!group) return;
                    Object.keys(group).forEach(function (key) {
                        if (typeof group[key] === 'string' && /^https?:/.test(group[key])) {
                            group[key] = group[key].split(/[?#]/)[0];
                        }
                    });
                });
                return event;
            },
            loaded: function (posthog) {
                // Clear a previous account before capturing signed-out visits or
                // switching accounts. Keep anonymous IDs stable between pages.
                var previousUser = posthog.get_property('$user_id');
                if (previousUser && previousUser !== config.userId) posthog.reset(true);
                if (config.userId) posthog.identify(config.userId);
                if (config.webAnalytics !== 'true') return;
                posthog.capture('$pageview');
                // A page shown after a completed action names its event in the markup.
                var done = document.querySelector('[data-analytics-event]');
                if (done) posthog.capture(done.dataset.analyticsEvent);
            }
        });
    };
    document.head.appendChild(sdk);
})();
