<?php
// The cases of phs's tests/more.rs: `php82 cases.php > cases.json` writes what PHP 8.2 answers.
// A value {"__hex": "..."} is bytes (not UTF-8); a float is {"__float": var_export}; a thrown
// error is {"__throw": class, "message": ...}.
function dec($v) {
    if (is_array($v)) {
        if (count($v) === 1 && isset($v['__hex'])) return hex2bin($v['__hex']);
        return array_map('dec', $v);
    }
    return $v;
}
function enc($v) {
    if (is_string($v) && !mb_check_encoding($v, 'UTF-8')) return ['__hex' => bin2hex($v)];
    if (is_float($v)) return ['__float' => var_export($v, true)];
    if (is_array($v)) { $o = []; foreach ($v as $k => $x) $o[$k] = enc($x); return $o; }
    return $v;
}
$H = fn($s) => ['__hex' => bin2hex($s)];
$cases = [
    ['addcslashes', "foo[bar]\n\t\x01é", 'A..Z'],
    ['addcslashes', "zoo['.']\n\t\x01", "\0..\37!@\177..\377z'"],
    ['addslashes', "O'Re\"il\\ly\0x"],
    ['stripslashes', "O\\'Re\\\\il\\0x\\"],
    ['strcmp', 'a', 'b'], ['strcmp', 'b', 'a'], ['strcmp', 'abc', 'abc'], ['strcmp', 'ab', 'abc'], ['strcmp', 'ก', 'a'],
    ['strcasecmp', 'HELLO', 'hello'], ['strcasecmp', 'a', 'B'], ['strcasecmp', 'a', 'D'], ['strcasecmp', 'abc', 'ab'], ['strcasecmp', 'ab', 'abcd'], ['strncasecmp', 'ab', 'abcd', 4], ['strncmp', 'ab', 'abcd', 4], ['strcmp', 'a', 'd'],
    ['strncmp', 'abcd', 'abcf', 3], ['strncasecmp', 'ABcd', 'abCF', 4],
    ['strnatcmp', 'img12', 'img10'], ['strnatcmp', 'img2', 'img10'], ['strnatcasecmp', 'IMG2', 'img10'],
    ['ord', 'A'], ['ord', 'ก'], ['ord', ''], ['chr', 65], ['chr', 321], ['chr', -1],
    ['bin2hex', "abc\xff"], ['hex2bin', '616263ff'], ['hex2bin', '6162z3'], ['hex2bin', 'abc'],
    ['base64_encode', 'ภาษาไผ่'], ['base64_encode', "\x00\xff\xfe"], ['base64_encode', ''], ['base64_encode', 'ab'],
    ['base64_decode', '4Lig4Liy4Lip4Liy4LmE4Lic4LmI'], ['base64_decode', 'YWJj ZA=='], ['base64_decode', 'YW*Jj', true], ['base64_decode', 'YW*Jj'],
    ['base64_decode', 'YQ='], ['base64_decode', 'YQ=', true], ['base64_decode', 'YQ==', true], ['base64_decode', 'Y', true], ['base64_decode', 'AP/+'],
    ['chunk_split', 'abcdefg', 3], ['chunk_split', 'abcdefg', 3, '|'], ['chunk_split', 'abc', 0],
    ['str_split', 'abcde', 2], ['str_split', ''], ['str_split', 'abc', 0],
    ['mb_str_split', 'ภาษาไทย', 2], ['mb_str_split', ''],
    ['ucwords', 'hello world-foo bar_baz'], ['ucwords', 'hello world-foo', '-'], ['lcfirst', 'Hello'],
    ['substr_replace', 'Hello World', 'PHP', 6, 5], ['substr_replace', 'Hello', 'X', -2], ['substr_replace', 'Hello', 'X', 1, -2], ['substr_replace', 'Hello', 'X', 10], ['substr_replace', 'Hello', 'X', 1, 0],
    ['str_getcsv', 'a,b,"c,d","e ""q"" f",,g'], ['str_getcsv', ''], ['str_getcsv', 'a;b;"c;d"', ';'], ['str_getcsv', 'a,"b\"c",d'], ['str_getcsv', 'x, "y" ,z'], ['str_getcsv', "a,b\n"], ['str_getcsv', 'a,'],
    ['vsprintf', '%04d-%02d %s', [2026, 5, 'ok']],
    ['rawurldecode', 'a%20b+c%E0%B8%81%zz'], ['urldecode', 'a%20b+c'],
    ['mb_strcut', 'กขค', 1, 4], ['mb_strcut', 'abcกขค', 2, 5], ['mb_strcut', 'กขค', -4],
    ['mb_convert_encoding', 'กข a', 'UTF-16BE', 'UTF-8'], ['mb_convert_encoding', 'กข a', 'TIS-620', 'UTF-8'], ['mb_convert_encoding', $H("\xa1\xa2 a"), 'UTF-8', 'TIS-620'],
    ['mb_convert_encoding', $H("\x0e\x01\x00a"), 'UTF-8', 'UTF-16BE'], ['mb_convert_encoding', 'é', 'ISO-8859-1', 'UTF-8'], ['mb_convert_encoding', 'ก', 'CP874', 'UTF-8'], ['mb_convert_encoding', 'ก', 'Windows-874', 'UTF-8'], ['iconv', 'UTF-8', 'TIS-620', 'กข a'], ['iconv', 'TIS-620', 'UTF-8', $H("\xa1\xa2")], ['iconv', 'UTF-8', 'ASCII//IGNORE', 'aกb'], ['mb_convert_encoding', 'x', 'NOPE'],
    ['mb_convert_case', 'hello WORLD ไทย', 2], ['mb_convert_case', 'abc', 0],
    ['ctype_digit', '0123'], ['ctype_digit', '12a'], ['ctype_digit', ''], ['ctype_digit', 5], ['ctype_digit', 48], ['ctype_digit', 300], ['ctype_alpha', 'abC'], ['ctype_alnum', 'ab1'], ['ctype_space', " \n\t"], ['ctype_xdigit', 'ff0A'], ['ctype_upper', 'AB'], ['ctype_lower', 'ab'], ['ctype_punct', '!?'],
    ['wordwrap', 'The quick brown fox sat over the lazy dog', 15, "\n", true], ['wordwrap', 'A very long woooooooooooord.', 8, "\n", true], ['wordwrap', 'A very long woooooooooooooooord. and something', 8, "\n", false], ['wordwrap', 'short', 10],
    ['strrev', 'abc'], ['stripos', 'Hello World', 'WORLD'], ['stripos', 'abc', 'x'], ['stripos', 'abcabc', 'B', 2], ['stripos', 'abc', 'a', 9], ['strripos', 'aXbxc', 'X'],
    ['substr_count', 'hello hello hello', 'll'], ['substr_count', 'aaa', 'aa'], ['substr_count', 'abcabc', 'b', 2], ['substr_count', 'abc', ''],
    ['strstr', 'user@example.com', '@'], ['strstr', 'user@example.com', '@', true], ['stristr', 'HayStack', 'st'], ['strstr', 'abc', 'x'], ['strrchr', 'a/b/c', '/'],
    ['str_ireplace', 'WORLD', 'there', 'Hello world World'], ['str_ireplace', ['A', 'b'], ['1', '2'], 'aAbB'],
    ['strip_tags', '<p>Hello <b>World</b><br/><!-- x --> & <a href="x>y">link</a></p>'], ['strip_tags', '<p>Hello <b>World</b></p>', '<b>'], ['strip_tags', '<p>a <i>b</i></p>', ['i']],
    ['str_word_count', "Hello fri3nd, you're looking good today!"],
    ['version_compare', '5.2', '5.10'], ['version_compare', '1.0.0', '1.0'], ['version_compare', '1.0rc1', '1.0'], ['version_compare', '1.0', '1.0.0-dev'], ['version_compare', '8.2.12', '8.1', '>='], ['version_compare', '1.0a', '1.0b'],
    ['version_compare', '1.0-pl1', '1.0'], ['version_compare', '', '1'], ['version_compare', '1.0', '1.0', 'eq'], ['version_compare', '1', '2', 'xx'], ['version_compare', '1.0.0', '1.0.0.0'], ['version_compare', 'v1.2', '1.2'],
    ['parse_url', 'https://user:pw@phai.monrak.net:8443/a/b.php?x=1&y[]=2#frag'], ['parse_url', '//example.com/path'], ['parse_url', '/just/a/path?q'], ['parse_url', 'mailto:a@b.c'],
    ['parse_url', 'http://example.com', 1], ['parse_url', 'http://example.com:99999'], ['parse_url', 'http:///x'], ['parse_url', 'host:80'], ['parse_url', 'host:80/x?y'], ['parse_url', 'a:b'], ['parse_url', 'http://[::1]:8080/x', 2], ['parse_url', 'https://phai.monrak.net', 5],
    ['intdiv', 7, 2], ['intdiv', -7, 2], ['intdiv', 1, 0], ['intdiv', PHP_INT_MIN, -1],
    ['fmod', 10, 3], ['fmod', -7.5, 2], ['sqrt', 16], ['pow', 2, 10], ['pow', 2, -1], ['pow', 2.5, 2], ['log', M_E], ['log', 8, 2], ['log10', 1000], ['exp', 1], ['is_nan', NAN], ['is_finite', INF], ['is_infinite', -INF],
    ['hexdec', 'ff'], ['hexdec', '0xFF'], ['hexdec', 'ffffffffffffffffff'], ['octdec', '777'], ['bindec', '1101'], ['dechex', 255], ['dechex', -1], ['decoct', 8], ['decbin', 5], ['base_convert', 'ff', 16, 2], ['base_convert', 'Zz', 36, 10], ['base_convert', '1', 1, 2],
    ['array_fill_keys', ['a', 5, 'b'], 0], ['array_pad', [1, 2], 4, 0], ['array_pad', [1, 2], -4, 0], ['array_pad', ['x' => 1, 5 => 2], 4, null], ['array_pad', [1, 2, 3], 2, 0],
    ['array_intersect', ['a' => 'green', 'red', 'blue'], ['b' => 'green', 'yellow', 'red']], ['array_intersect', [1, '1', 2], ['1']],
    ['array_diff_assoc', ['a' => 'green', 'b' => 'brown', 'c' => 'blue', 'red'], ['a' => 'green', 'yellow', 'red']],
    ['array_count_values', [1, 'hello', 1, 'world', 'hello', '1']], ['array_product', [2, '3', 4.0]], ['array_product', []], ['array_is_list', [1, 2]], ['array_is_list', [1 => 1]],
    ['var_export', [1, 'a' => [true, null], 'b' => 1.5, 'c' => "it's \\ ok", 'd' => 1.0, 'e' => 0.1, 'f' => -0.0, 'g' => 1e100, 'h' => 1.5e-7, 'i' => 123456789012345678.0, 'j' => [], 'k' => 100000000000000.0], true],
    ['var_export', "a\0b", true], ['var_export', 0.30000000000000004, true], ['var_export', -1.25, true],
    ['filter_var', 'a@b.co', FILTER_VALIDATE_EMAIL], ['filter_var', 'a@b', FILTER_VALIDATE_EMAIL], ['filter_var', 'a..b@c.com', FILTER_VALIDATE_EMAIL], ['filter_var', 'first.last+tag@sub.example.co.th', FILTER_VALIDATE_EMAIL],
    ['filter_var', '.a@b.com', FILTER_VALIDATE_EMAIL], ['filter_var', 'a@-b.com', FILTER_VALIDATE_EMAIL], ['filter_var', 'สมชาย@b.com', FILTER_VALIDATE_EMAIL], ['filter_var', 'a b@c.com', FILTER_VALIDATE_EMAIL], ['filter_var', '', FILTER_VALIDATE_EMAIL],
    ['filter_var', 'yes', FILTER_VALIDATE_BOOL], ['filter_var', 'Off', FILTER_VALIDATE_BOOL], ['filter_var', 'maybe', FILTER_VALIDATE_BOOL], ['filter_var', 'maybe', FILTER_VALIDATE_BOOL, FILTER_NULL_ON_FAILURE], ['filter_var', '', FILTER_VALIDATE_BOOL, FILTER_NULL_ON_FAILURE], ['filter_var', true, FILTER_VALIDATE_BOOL], ['filter_var', ' 1 ', FILTER_VALIDATE_BOOL],
    ['filter_var', '42', FILTER_VALIDATE_INT], ['filter_var', '042', FILTER_VALIDATE_INT], ['filter_var', ' -7 ', FILTER_VALIDATE_INT], ['filter_var', '4.2', FILTER_VALIDATE_INT], ['filter_var', '5', FILTER_VALIDATE_INT, ['options' => ['min_range' => 1, 'max_range' => 4]]],
    ['filter_var', '3.14', FILTER_VALIDATE_FLOAT], ['filter_var', 'abc', FILTER_VALIDATE_FLOAT], ['filter_var', 'https://phai.monrak.net/x?y=1', FILTER_VALIDATE_URL], ['filter_var', 'phai.monrak.net', FILTER_VALIDATE_URL],
    ['filter_var', '192.168.1.1', FILTER_VALIDATE_IP], ['filter_var', '::1', FILTER_VALIDATE_IP], ['filter_var', '999.1.1.1', FILTER_VALIDATE_IP], ['filter_var', 'hello', FILTER_DEFAULT],
    ['gmdate', 'Y-m-d H:i:s', 0], ['gmdate', 'D, d M Y H:i:s \G\M\T', 1765591200],
    ['pack', 'N', 1], ['pack', 'NN', 258, 4294967295], ['pack', 'nnnnnn', 1, 2, 3, 4, 5, 6], ['pack', 'nC', 515, 7], ['pack', 'n', 65536 + 3], ['pack', 'C*', 65, 66, 67], ['pack', 'a5A5Z5', 'ab', 'cd', 'efghij'], ['pack', 'H*', 'deadbeef'], ['pack', 'h3', 'abc'],
    ['pack', 'vVJP', 1, 2, 3, 4], ['pack', 'c', -1], ['pack', 'x2X1@4'], ['pack', 'N'], ['pack', 'Z*', 'ab'], ['pack', 'E', 1.5], ['pack', 'q', -2], ['pack', 'y', 1],
    ['unpack', 'C*', 'ABC'], ['unpack', 'Nlen/Cflag', $H("\0\0\1\2\7")], ['unpack', 'n2x/Cz', $H("\0\1\0\2\3")], ['unpack', 'C2p', 'AB'], ['unpack', 'C1p', 'AB'], ['unpack', 'H*', $H("\xde\xad")], ['unpack', 'a3s/A3t/Z3u', "a\0 b \0c\0d"],
    ['unpack', 'N', 'ab'], ['unpack', 'c', $H("\xff")], ['unpack', 'J', $H("\x00\x00\x00\x00\x00\x00\x01\x00")], ['unpack', 'E', $H("\x3f\xf8\x00\x00\x00\x00\x00\x00")], ['unpack', 'C', 'ABC', 2],
    ['hash', 'sha256', 'abc'], ['hash', 'sha1', 'abc'], ['hash', 'md5', ''], ['hash', 'sha512', 'ภาษาไผ่'], ['hash', 'sha384', 'abc'], ['hash', 'crc32b', 'The quick brown fox jumped over the lazy dog.'], ['hash', 'nope', 'x'], ['hash', 'sha256', 'abc', true],
    ['hash', 'sha1', str_repeat('a', 1000)], ['hash_hmac', 'sha256', 'data', 'key'], ['hash_hmac', 'sha512', 'data', str_repeat('k', 200)], ['hash_hmac', 'md5', 'data', 'key'], ['hash_hmac', 'sha1', 'data', 'key', true], ['hash_hmac', 'crc32b', 'x', 'k'],
    ['md5', 'abc'], ['sha1', ''], ['crc32', 'The quick brown fox jumped over the lazy dog.'], ['hash_equals', 'abc', 'abc'], ['hash_equals', 'abc', 'abd'], ['hash_equals', 'abc', 1],
];
$out = [];
foreach ($cases as $c) {
    $f = array_shift($c);
    $args = dec($c);
    set_error_handler(fn() => true);
    try {
        $r = enc($f(...$args));
    } catch (Throwable $e) {
        $r = ['__throw' => get_class($e), 'message' => $e->getMessage()];
    }
    restore_error_handler();
    $out[] = ['f' => $f, 'args' => enc($args), 'r' => $r];
}
// bcrypt with a salt given (crypt), and hashes made by password_hash for phs to verify
$bc = [];
foreach ([['secret', 'abcdefghijklmnopqrstuu', 4], ['ภาษาไผ่ 2026', 'ABCDEFGHIJKLMNOPQRSTUu', 5], ['', '..........................', 4], [str_repeat('x', 80), 'saltsaltsaltsaltsaltsO', 4]] as [$pw, $salt, $cost]) {
    $bc[] = [$pw, $salt, $cost, crypt($pw, sprintf('$2y$%02d$', $cost) . $salt)];
}
$made = [];
foreach (['admin1234', 'รหัสผ่าน', ''] as $pw) {
    $made[] = [$pw, password_hash($pw, PASSWORD_DEFAULT)];
}
$made[] = ['pw', password_hash('pw', PASSWORD_BCRYPT, ['cost' => 4])];
echo json_encode(['cases' => $out, 'bcrypt' => $bc, 'made' => $made], JSON_UNESCAPED_UNICODE | JSON_PRETTY_PRINT | JSON_PRESERVE_ZERO_FRACTION), "\n";
