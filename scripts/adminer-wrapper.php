<?php
/**
 * Root-owned r3panel Adminer wrapper.
 *
 * nginx authenticates the panel session (or Basic credentials) with
 * auth_request and sets R3PANEL_DB_USER from the username in the URL. The
 * user PHP-FPM pool runs as that Unix uid, so MariaDB's unix_socket
 * authentication accepts the account with an empty password. The wrapper
 * pins Adminer's login to that account and submits the prefilled login form
 * automatically, giving the panel a passwordless hand-off to Adminer.
 */

$r3panel_user = $_SERVER['R3PANEL_DB_USER'] ?? getenv('R3PANEL_DB_USER');
if (!is_string($r3panel_user) || !preg_match('/^[a-z][a-z0-9_]{1,31}$/', $r3panel_user)) {
    http_response_code(500);
    header('Content-Type: text/plain; charset=utf-8');
    exit("r3panel Adminer configuration error\n");
}

// Serve the root-owned SolidJS theme bundle through the existing authenticated
// Adminer PHP route so routine updates do not need to change nginx config.
$r3panel_path = parse_url((string) ($_SERVER['REQUEST_URI'] ?? ''), PHP_URL_PATH);
$r3panel_method = strtoupper((string) ($_SERVER['REQUEST_METHOD'] ?? 'GET'));
if (
    ($r3panel_method === 'GET' || $r3panel_method === 'HEAD')
    && is_string($r3panel_path)
    && preg_match('#/adminer/[a-z][a-z0-9_]{1,31}/adminer\.js$#', $r3panel_path)
) {
    $r3panel_asset = __DIR__ . '/adminer.js';
    if (!is_file($r3panel_asset) || is_link($r3panel_asset)) {
        http_response_code(404);
        header('Content-Type: text/plain; charset=utf-8');
        exit("r3panel Adminer asset not found\n");
    }
    header('Content-Type: application/javascript; charset=utf-8');
    header('Cache-Control: public, max-age=31536000, immutable');
    header('X-Content-Type-Options: nosniff');
    header('Content-Length: ' . (string) filesize($r3panel_asset));
    readfile($r3panel_asset);
    exit;
}

// Server-side block for panel-managed or unavailable Adminer actions. The
// stylesheet also hides these controls, and MariaDB grants remain the final
// security boundary (for example arbitrary SQL is still checked by MariaDB).
$r3panel_blocked = false;
foreach (['privileges', 'processlist', 'variables', 'status', 'user'] as $r3panel_key) {
    if (isset($_GET[$r3panel_key])) {
        $r3panel_blocked = true;
        break;
    }
}
if (isset($_GET['database']) && !isset($_GET['db'])) {
    $r3panel_blocked = true;
}
if ($r3panel_method === 'POST') {
    foreach (['kill', 'grant', 'revoke'] as $r3panel_key) {
        if (!empty($_POST[$r3panel_key])) {
            $r3panel_blocked = true;
            break;
        }
    }
    // Database deletion is a database-list/database-page POST; the same
    // parameter on a db/table page is a table/view/event drop.
    if (!empty($_POST['drop']) && (!isset($_GET['db']) || isset($_GET['database']))) {
        $r3panel_blocked = true;
    }
}
if ($r3panel_blocked) {
    http_response_code(403);
    header('Content-Type: text/plain; charset=utf-8');
    exit("r3panel: this Adminer action is disabled\n");
}

// Pin the login form and auth URL to the account derived from the panel URL.
$_GET['username'] = $r3panel_user;
if (isset($_GET['db'])) {
    if (!is_string($_GET['db']) || !preg_match('/^[a-z0-9][a-z0-9_]{0,63}$/', $_GET['db'])) {
        unset($_GET['db']);
    }
}

// Fetch a full explorer page of rows for the client-side table pagination.
if (isset($_GET['select']) && !isset($_GET['limit'])) {
    $_GET['limit'] = '100';
}

// Default new tables to InnoDB (the MySQL/MariaDB default storage engine)
// instead of Adminer's ambiguous "(engine)" placeholder.
if (empty($_COOKIE['adminer_engine'])) {
    $_COOKIE['adminer_engine'] = 'InnoDB';
}

function r3panel_adminer_theme_config(): array
{
    return [
        'brand' => [
            'title' => 'r3panel',
            'subtitle' => 'Adminer',
            'logo' => 'data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCA1MDIuNCA1MDIuNCI+PHBvbHlnb24gZmlsbD0iIzcwN0Y3RCIgcG9pbnRzPSIxMjUuNiw0NjcuMiAwLDI1MS4yIDEyNS42LDM1LjIgMzc2LjgsMzUuMiA1MDIuNCwyNTEuMiAzNzYuOCw0NjcuMiIvPjxwb2x5Z29uIGZpbGw9IiM2MTcyNzAiIHBvaW50cz0iMTI1LjYsNDY3LjIgMCwyNTEuMiAyMTkuMiwxODAuOCAzNzYuOCwzNS4yIDUwMi40LDI1MS4yIDM1MC40LDQyNy4yIi8+PC9zdmc+',
        ],
        'tokens' => [
            'backdrop' => 'rgba(24, 34, 32, 0.48)',
            'badge-bg' => '#edf2f1',
            'badge-text' => '#3f4d4b',
            'bg' => '#f1f4f3',
            'border' => '#d4dedc',
            'border-strong' => '#b5c4c1',
            'brand-mark-bg' => '#f4f8f7',
            'brand-mark-ring' => 'rgba(97, 114, 112, 0.16)',
            'code-bg' => '#24302e',
            'code-text' => '#e4ecea',
            'danger' => '#b42318',
            'danger-border' => '#f4b9b2',
            'danger-hover' => '#921d14',
            'danger-soft' => '#fef0ee',
            'field-label' => '#303846',
            'focus-ring' => 'rgba(97, 114, 112, 0.35)',
            'font' => '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif',
            'good' => '#166534',
            'good-soft' => '#eaf7ee',
            'info' => '#3f6b66',
            'info-soft' => '#e6f0ee',
            'input-bg' => '#ffffff',
            'login-bg' => 'linear-gradient(145deg, #e8efee 0%, #f8faf9 55%, #e2ebe9 100%)',
            'logo-dark' => '#617270',
            'logo-light' => '#707f7d',
            'mono' => 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
            'notice-bg' => '#f2f7f6',
            'notice-border' => '#c7d6d3',
            'notice-text' => '#2d4340',
            'on-danger' => '#ffffff',
            'primary' => '#617270',
            'primary-contrast' => '#ffffff',
            'primary-hover' => '#4e5f5d',
            'primary-soft' => '#e6eeed',
            'radius' => '10px',
            'shadow' => '0 10px 30px rgba(30, 41, 39, 0.09)',
            'sidebar' => '#303b39',
            'sidebar-muted' => '#aebbb8',
            'surface' => '#ffffff',
            'surface-muted' => '#f7f9f9',
            'text' => '#1e2927',
            'text-muted' => '#596866',
            'warn' => '#92400e',
            'warn-soft' => '#fff5e0',
        ],
        'darkTokens' => [
            'backdrop' => 'rgba(0, 0, 0, 0.65)',
            'badge-bg' => '#2b3533',
            'badge-text' => '#d7e0de',
            'bg' => '#121817',
            'border' => '#34423f',
            'border-strong' => '#4b5d59',
            'brand-mark-bg' => '#263230',
            'brand-mark-ring' => 'rgba(143, 165, 162, 0.2)',
            'code-bg' => '#0d1211',
            'code-text' => '#dce7e5',
            'danger' => '#f97066',
            'danger-border' => '#6b2c27',
            'danger-hover' => '#ff8a80',
            'danger-soft' => '#3b1d1a',
            'field-label' => '#cfdad7',
            'focus-ring' => 'rgba(126, 155, 149, 0.4)',
            'font' => '-apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif',
            'good' => '#6ee7a0',
            'good-soft' => '#173323',
            'info' => '#8fbdb6',
            'info-soft' => '#1b3230',
            'input-bg' => '#1b2321',
            'login-bg' => 'linear-gradient(145deg, #101615 0%, #17201e 55%, #0f1514 100%)',
            'logo-dark' => '#708884',
            'logo-light' => '#8fa5a2',
            'mono' => 'ui-monospace, SFMono-Regular, Menlo, Consolas, monospace',
            'notice-bg' => '#1c2f2c',
            'notice-border' => '#35514c',
            'notice-text' => '#cfe1dd',
            'on-danger' => '#1a0b0a',
            'primary' => '#7e9b95',
            'primary-contrast' => '#0e1413',
            'primary-hover' => '#9cb8b2',
            'primary-soft' => '#243432',
            'radius' => '10px',
            'shadow' => '0 10px 30px rgba(0, 0, 0, 0.35)',
            'sidebar' => '#0f1514',
            'sidebar-muted' => '#94a5a2',
            'surface' => '#1b2321',
            'surface-muted' => '#232d2b',
            'text' => '#e7efed',
            'text-muted' => '#a5b5b2',
            'warn' => '#f5b971',
            'warn-soft' => '#3a2a14',
        ],
    ];
}

function adminer_object()
{
    $user = $GLOBALS['r3panel_user'];
    return new class ($user) extends \Adminer\Adminer {
        private string $r3panel_user;

        public function __construct(string $user)
        {
            $this->r3panel_user = $user;
        }

        public function credentials()
        {
            return ['localhost', $this->r3panel_user, ''];
        }

        public function login($login, $password)
        {
            return $login === $this->r3panel_user;
        }

        public function loginForm(): void
        {
            parent::loginForm();
            echo \Adminer\script(
                "var f=document.querySelector('form[method=post]');"
                . "if(f&&!sessionStorage.getItem('r3panel_adminer_autologin')){"
                . "sessionStorage.setItem('r3panel_adminer_autologin','1');f.submit();}"
            );
        }

        public function head($dark = null)
        {
            echo \Adminer\script(
                'window.AdminerThemeConfig=' . json_encode(
                    r3panel_adminer_theme_config(),
                    JSON_UNESCAPED_SLASHES | JSON_HEX_TAG | JSON_HEX_AMP | JSON_HEX_APOS | JSON_HEX_QUOT
                ) . ';'
            );
            $script = __DIR__ . '/adminer.js';
            $version = is_file($script) ? (string) filemtime($script) : '1';
            echo \Adminer\script_src('adminer.js?v=' . rawurlencode($version), true);
            return true;
        }
    };
}

require __DIR__ . '/adminer.php';
