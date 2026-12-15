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

// Pin the login form and auth URL to the account derived from the panel URL.
$_GET['username'] = $r3panel_user;
if (isset($_GET['db'])) {
    if (!is_string($_GET['db']) || !preg_match('/^[a-z0-9][a-z0-9_]{0,63}$/', $_GET['db'])) {
        unset($_GET['db']);
    }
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
    };
}

require __DIR__ . '/adminer.php';
