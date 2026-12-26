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
            $script = __DIR__ . '/adminer.js';
            $version = is_file($script) ? (string) filemtime($script) : '1';
            echo \Adminer\script('window.AdminerThemeConfig = { showDonationNote: false, showCreateDatabase: false, showLogout: false };');
            echo \Adminer\script_src('adminer.js?v=' . rawurlencode($version), true);
            return true;
        }
    };
}

require __DIR__ . '/adminer.php';
