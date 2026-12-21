<?php
// Phai Tunnel 1 - Phai License 1.1 (Phai Studio's phai-data writes this file).
//
// A program of Phai's (Phai Database Studio) reaches the MySQL or MariaDB server this web host
// can reach through this one file, over HTTPS: each request is sealed with the key below, and so
// is each answer. Only the copy of the program that made this file has the key. Anyone who has
// it can run SQL here with a database user's name and password, so keep it to yourself, and
// delete this file when it is no longer used. A visit with a browser shows only "ready".
//
// Needs PHP 5.6 or newer with mysqli (most hosts have both).

define('PHAI_TUNNEL_KEY', '{{KEY}}');

@ini_set('display_errors', '0');
@ini_set('zlib.output_compression', '0');
@set_time_limit(0);

function pt_fail($status, $text)
{
    while (ob_get_level() > 0) {
        @ob_end_clean();
    }
    if (!headers_sent()) {
        header('Content-Type: text/plain; charset=utf-8', true, $status);
        header('Cache-Control: no-store');
    }
    echo 'phai-tunnel: ' . $text . "\n";
    exit;
}

if (!isset($_SERVER['REQUEST_METHOD']) || $_SERVER['REQUEST_METHOD'] !== 'POST') {
    header('Content-Type: text/plain; charset=utf-8');
    header('Cache-Control: no-store');
    echo "Phai Tunnel 1: ready\n";
    if (!function_exists('mysqli_init')) {
        echo "mysqli: missing - this host's PHP needs its mysqli extension\n";
    }
    exit;
}
if (!preg_match('/^[0-9a-f]{64}$/', PHAI_TUNNEL_KEY)) {
    pt_fail(500, 'the key in this file is damaged: make the file again');
}
if (((int)ini_get('mbstring.func_overload')) & 2) {
    pt_fail(500, "this host's PHP has mbstring.func_overload on, which changes how bytes are counted: turn it off for this folder");
}
$head = isset($_SERVER['HTTP_X_PHAI_TUNNEL']) ? $_SERVER['HTTP_X_PHAI_TUNNEL'] : '';
if (!preg_match('/^1\.([0-9]{1,12})\.([0-9a-f]{32})\.([0-9a-f]{64})$/', $head, $m)) {
    pt_fail(400, 'not a Phai Tunnel request');
}
$body = file_get_contents('php://input');
if ($body === false) {
    $body = '';
}
if ($body === '' && isset($_SERVER['CONTENT_LENGTH']) && (int)$_SERVER['CONTENT_LENGTH'] > 0) {
    pt_fail(413, "the request is larger than this host takes (PHP's post_max_size is " . ini_get('post_max_size') . ')');
}
$key = pack('H*', PHAI_TUNNEL_KEY);
$PT_ENC = hash_hmac('sha256', 'phai-tunnel enc', $key, true);
$PT_MAC = hash_hmac('sha256', 'phai-tunnel mac', $key, true);
$PT_NONCE = pack('H*', $m[2]);
if (!hash_equals(hash_hmac('sha256', 'q' . $m[1] . "\n" . $PT_NONCE . $body, $PT_MAC), $m[3])) {
    pt_fail(403, 'wrong key: this file was made by another copy of the program, or made again since');
}
$skew = time() - (int)$m[1];
if ($skew > 300 || $skew < -300) {
    pt_fail(403, "this host's clock and the computer's differ by " . abs($skew) . ' seconds (5 minutes at most): set the right time');
}

// The keystream: HMAC-SHA256 of the direction, the request's nonce and the block's number.
function pt_xor($data, $dir, $block)
{
    global $PT_ENC, $PT_NONCE;
    $n = strlen($data);
    if ($n === 0) {
        return '';
    }
    $ks = '';
    $blocks = ($n + 31) >> 5;
    for ($i = 0; $i < $blocks; $i++) {
        $ks .= hash_hmac('sha256', $dir . $PT_NONCE . pack('NN', 0, $block + $i), $PT_ENC, true);
    }
    return $data ^ substr($ks, 0, $n);
}

$PT_IN = pt_xor($body, 'q', 0);
$PT_AT = 0;
unset($body);

// What was asked: tokens, each `<length>:<bytes>`, or `~` for NULL.
function pt_tok()
{
    global $PT_IN, $PT_AT;
    if ($PT_AT >= strlen($PT_IN)) {
        throw new Exception('the request ended early');
    }
    if ($PT_IN[$PT_AT] === '~') {
        $PT_AT++;
        return null;
    }
    $c = strpos($PT_IN, ':', $PT_AT);
    if ($c === false || $c === $PT_AT || $c - $PT_AT > 10) {
        throw new Exception('the request is damaged');
    }
    $len = substr($PT_IN, $PT_AT, $c - $PT_AT);
    if (strspn($len, '0123456789') !== strlen($len)) {
        throw new Exception('the request is damaged');
    }
    $len = (int)$len;
    if ($c + 1 + $len > strlen($PT_IN)) {
        throw new Exception('the request ended early');
    }
    $v = (string)substr($PT_IN, $c + 1, $len);
    $PT_AT = $c + 1 + $len;
    return $v;
}

function pt_t($v)
{
    return $v === null ? '~' : strlen($v) . ':' . $v;
}

// The answer, sealed as it goes: `PHAITUN1`, the frames encrypted, then their HMAC.
$PT_BUF = '';
$PT_BLOCK = 0;
$PT_HASH = hash_init('sha256', HASH_HMAC, $PT_MAC);
hash_update($PT_HASH, 'r' . $PT_NONCE);

function pt_flush($last)
{
    global $PT_BUF, $PT_BLOCK, $PT_HASH;
    $n = $last ? strlen($PT_BUF) : (strlen($PT_BUF) >> 5) << 5;
    if ($n === 0) {
        return;
    }
    $ct = pt_xor(substr($PT_BUF, 0, $n), 'r', $PT_BLOCK);
    $PT_BUF = (string)substr($PT_BUF, $n);
    $PT_BLOCK += $n >> 5;
    hash_update($PT_HASH, $ct);
    echo $ct;
}

function pt_out($s)
{
    global $PT_BUF;
    $PT_BUF .= $s;
    if (strlen($PT_BUF) >= 65536) {
        pt_flush(false);
    }
}

function pt_end()
{
    global $PT_HASH;
    pt_out('Z');
    pt_flush(true);
    echo hash_final($PT_HASH, true);
    exit;
}

function pt_error($code, $state, $message)
{
    pt_out('E' . pt_t((string)$code) . pt_t((string)$state) . pt_t((string)$message));
    pt_end();
}

// One value of a prepared statement's row: as MySQL's text would give it.
function pt_cell($v, $single)
{
    if ($v === null) {
        return '~';
    }
    if (is_float($v)) {
        return ($single ? 'g' : 'd') . pt_t(str_replace(',', '.', sprintf('%.17g', $v)));
    }
    return pt_t((string)$v);
}

// SQL as text, one statement or several: the frames of each result, or the error that stopped it.
function pt_text($db, $sql, $max)
{
    $out = '';
    if (!$db->multi_query($sql)) {
        return array($out, array($db->errno, $db->sqlstate, $db->error));
    }
    while (true) {
        $r = $db->use_result();
        if ($r) {
            $fields = $r->fetch_fields();
            $out .= 'C' . pt_t((string)count($fields));
            foreach ($fields as $f) {
                $out .= pt_t($f->name);
            }
            $n = 0;
            while ($row = $r->fetch_row()) {
                if ($max < 0 || $n < $max) {
                    $out .= 'R';
                    foreach ($row as $v) {
                        $out .= pt_t($v);
                    }
                }
                $n++;
            }
            $r->free();
            if ($db->errno) {
                return array($out, array($db->errno, $db->sqlstate, $db->error));
            }
            $out .= 'D' . pt_t($max >= 0 && $n > $max ? '1' : '0');
        } elseif ($db->errno) {
            return array($out, array($db->errno, $db->sqlstate, $db->error));
        } else {
            $out .= 'A' . pt_t((string)$db->affected_rows);
        }
        if (!$db->more_results()) {
            return array($out, null);
        }
        if (!$db->next_result()) {
            return array($out, array($db->errno, $db->sqlstate, $db->error));
        }
    }
}

// One statement with `?` marks, its values apart from it.
function pt_prepared($db, $sql, $params, $max)
{
    $st = $db->prepare($sql);
    if (!$st) {
        return array('', array($db->errno, $db->sqlstate, $db->error));
    }
    if (count($params) !== $st->param_count) {
        return array('', array(0, 'HY000', 'the statement has ' . $st->param_count . ' marks but ' . count($params) . ' values were given'));
    }
    if (count($params) > 0) {
        $refs = array(str_repeat('s', count($params)));
        foreach ($params as $k => $v) {
            $refs[] = &$params[$k];
        }
        call_user_func_array(array($st, 'bind_param'), $refs);
    }
    if (!$st->execute()) {
        return array('', array($st->errno, $st->sqlstate, $st->error));
    }
    $meta = $st->result_metadata();
    if (!$meta) {
        $out = 'A' . pt_t((string)$st->affected_rows);
        $st->close();
        return array($out, null);
    }
    $fields = $meta->fetch_fields();
    $single = array();
    $out = 'C' . pt_t((string)count($fields));
    foreach ($fields as $f) {
        $out .= pt_t($f->name);
        $single[] = $f->type === MYSQLI_TYPE_FLOAT;
    }
    $n = 0;
    $row_out = function ($row) use (&$out, &$n, $max, $single) {
        if ($max < 0 || $n < $max) {
            $out .= 'R';
            $i = 0;
            foreach ($row as $v) {
                $out .= pt_cell($v, $single[$i]);
                $i++;
            }
        }
        $n++;
    };
    if (method_exists($st, 'get_result')) {
        $r = $st->get_result();
        if ($r) {
            while ($row = $r->fetch_row()) {
                $row_out($row);
            }
            $r->free();
        }
    } else {
        $vals = array_fill(0, count($fields), null);
        $refs = array();
        foreach ($vals as $k => $v) {
            $refs[] = &$vals[$k];
        }
        call_user_func_array(array($st, 'bind_result'), $refs);
        while ($st->fetch()) {
            $copy = array();
            foreach ($vals as $v) {
                $copy[] = $v;
            }
            $row_out($copy);
        }
    }
    if ($st->errno) {
        return array($out, array($st->errno, $st->sqlstate, $st->error));
    }
    $st->close();
    $out .= 'D' . pt_t($max >= 0 && $n > $max ? '1' : '0');
    return array($out, null);
}

function pt_max($t)
{
    return $t === 'all' ? -1 : (int)$t;
}

function pt_params()
{
    $n = (int)pt_tok();
    $params = array();
    for ($i = 0; $i < $n; $i++) {
        $params[] = pt_tok();
    }
    return $params;
}

while (ob_get_level() > 0) {
    @ob_end_clean();
}
header('Content-Type: application/octet-stream');
header('Cache-Control: no-store');
header('X-Content-Type-Options: nosniff');
echo 'PHAITUN1';

try {
    $version = pt_tok();
    if ($version !== '1') {
        pt_error(0, 'HY000', 'this phai-tunnel.php speaks version 1 and the program version ' . $version . ': make the file again');
    }
    $action = pt_tok();
    $host = pt_tok();
    $port = (int)pt_tok();
    $user = pt_tok();
    $password = pt_tok();
    $database = pt_tok();
    if (!function_exists('mysqli_init')) {
        pt_error(0, 'HY000', "this host's PHP has no mysqli: turn on its mysqli extension");
    }
    mysqli_report(MYSQLI_REPORT_OFF);
    $db = mysqli_init();
    $db->options(MYSQLI_OPT_CONNECT_TIMEOUT, 10);
    if (!@$db->real_connect($host, $user, $password, $database === null ? '' : $database, $port > 0 ? $port : 3306)) {
        pt_error($db->connect_errno ? $db->connect_errno : mysqli_connect_errno(), 'HY000', $db->connect_error ? $db->connect_error : mysqli_connect_error());
    }
    if (!@$db->set_charset('utf8mb4')) {
        @$db->set_charset('utf8');
    }
    pt_out('H' . pt_t($db->server_info));
    if ($action === 'hello') {
        pt_end();
    } elseif ($action === 'query') {
        $max = pt_max(pt_tok());
        list($out, $err) = pt_text($db, pt_tok(), $max);
        pt_out($out);
        if ($err) {
            pt_error($err[0], $err[1], $err[2]);
        }
        pt_end();
    } elseif ($action === 'execute') {
        $max = pt_max(pt_tok());
        $sql = pt_tok();
        list($out, $err) = pt_prepared($db, $sql, pt_params(), $max);
        pt_out($out);
        if ($err) {
            pt_error($err[0], $err[1], $err[2]);
        }
        pt_end();
    } elseif ($action === 'batch') {
        // One transaction: `dry` runs the steps and undoes them, answering the last; `commit`
        // runs them and keeps them only if every read gives what it gave before.
        $commit = pt_tok() === 'commit';
        $count = (int)pt_tok();
        if (!$db->query('START TRANSACTION')) {
            pt_error($db->errno, $db->sqlstate, $db->error);
        }
        for ($s = 0; $s < $count; $s++) {
            $kind = pt_tok();
            $sql = pt_tok();
            $params = pt_params();
            $expect = pt_tok();
            if ($kind === 'q') {
                list($out, $err) = pt_text($db, $sql, -1);
            } else {
                list($out, $err) = pt_prepared($db, $sql, $params, 0);
            }
            if ($err) {
                $db->query('ROLLBACK');
                pt_error($err[0], $err[1], $err[2]);
            }
            $digest = hash('sha256', $out);
            if ($commit && $expect !== null && !hash_equals($expect, $digest)) {
                $db->query('ROLLBACK');
                pt_error(0, 'PT001', 'what was read in the transaction changed before it was kept');
            }
            if (!$commit && $s === $count - 1) {
                pt_out($out . 'G' . pt_t($digest));
            }
        }
        if (!$db->query($commit ? 'COMMIT' : 'ROLLBACK')) {
            pt_error($db->errno, $db->sqlstate, $db->error);
        }
        pt_end();
    } else {
        pt_error(0, 'HY000', 'unknown action ' . $action);
    }
} catch (Exception $e) {
    pt_error(0, 'HY000', $e->getMessage());
}
