// Firefox settings for the Akari kiosk (copied into the profile on every start)
user_pref("browser.aboutwelcome.enabled", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("startup.homepage_welcome_url", "");
user_pref("startup.homepage_welcome_url.additional", "");
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.sessionstore.max_resumed_crashes", 0);
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.warnOnQuit", false);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("toolkit.telemetry.enabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.auto", false);
user_pref("app.normandy.enabled", false);
user_pref("extensions.pocket.enabled", false);
user_pref("browser.translations.automaticallyPopup", false);
user_pref("browser.ml.chat.enabled", false);
user_pref("browser.newtabpage.enabled", false);
user_pref("browser.download.useDownloadDir", false);
user_pref("intl.accept_languages", "ja,en");
user_pref("intl.locale.requested", "ja");
user_pref("font.language.group", "ja");
// GPU: use it for WebGL and compositing
user_pref("webgl.force-enabled", true);
user_pref("webgl.disabled", false);
user_pref("gfx.webrender.all", true);
user_pref("layers.acceleration.force-enabled", true);
user_pref("gfx.canvas.accelerated", true);
// keep the AI's apps from opening windows or leaving the page
user_pref("dom.disable_open_during_load", true);
user_pref("dom.popup_maximum", 0);
user_pref("ui.key.menuAccessKeyFocuses", false);
user_pref("browser.link.open_newwindow", 1);
user_pref("full-screen-api.warning.timeout", 0);
user_pref("ui.prefersReducedMotion", 0);
