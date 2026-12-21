<?php
// php82 writes what phs's serialize, unserialize and sessions must match (tests/sapi.rs):
//   php cases.php  -> cases.json, and sess_<id> (a session file PHP's "php" handler wrote)
$values = [
    null, true, false, 0, -7, PHP_INT_MAX, 1.5, 0.1, -0.0, 1e100, 3.0, "", "ไผ่", "a\"b;c}", "\x00\xff\xfe",
    [], [1, 2, 3], ['a' => 1, 'b' => [true, null]], [5 => 'x', '7' => 'y', 'k' => ['n' => [1.25]]], ['01' => 1, '-3' => 2],
];
$out = ['serialize' => [], 'session' => null, 'bad' => []];
foreach ($values as $v) {
    $out['serialize'][] = ['value' => is_string($v) ? ['__hex' => bin2hex($v)] : (is_float($v) ? ['__float' => var_export($v, true)] : $v), 'php' => bin2hex(serialize($v))];
}
foreach (['', 'x', 'i:5', 's:5:"abc";', 'a:1:{i:0;i:1;', 'b:2;', 'N', 'i:1;junk', 'R:1;', 'a:-1:{}'] as $bad) {
    $out['bad'][] = [$bad, @unserialize($bad) === false];
}
@mkdir(__DIR__ . '/sess', 0700);
session_save_path(__DIR__ . '/sess');
session_id('phs0test0session0id0abcdef0123');
session_start();
$_SESSION = ['user_id' => 'admin', 'seen' => 1765591200, '_csrf' => str_repeat('ab', 32), 'list' => [1, 'ไทย', ['x' => null]], 'f' => 0.5];
session_write_close();
$out['session'] = ['id' => 'phs0test0session0id0abcdef0123', 'file' => bin2hex(file_get_contents(__DIR__ . '/sess/sess_phs0test0session0id0abcdef0123')), 'values' => $_SESSION];
file_put_contents(__DIR__ . '/cases.json', json_encode($out, JSON_PRETTY_PRINT | JSON_UNESCAPED_UNICODE | JSON_PRESERVE_ZERO_FRACTION));
array_map('unlink', glob(__DIR__ . '/sess/*'));
rmdir(__DIR__ . '/sess');
