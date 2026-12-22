# Keep the signing key off the org node

Anyone holding the organisation's signing key can make any node trusted. With
`signing-key` in a file on the org node, whoever takes over the org node has
that power. Keep the key in a KMS or on a hardware key where you can: the org
node can then only ask for signatures, and each one is recorded where the key
lives.

## A signer command

In the [enrollment settings](sign-in.md#3-run-the-org-node-with-enrollment),
put `signer` in place of `signing-key`: a command that reads the bytes to sign
on stdin and prints an Ed25519 signature (raw, or in base64), and the key's
public half (as in `org-ca`, or PEM, or a file holding either):

```json
"signer": {
  "command": ["aws", "kms", "sign", "--key-id", "alias/noosphere",
              "--message", "fileb:///dev/stdin", "--message-type", "RAW",
              "--signing-algorithm", "ED25519_SHA_512",
              "--output", "text", "--query", "Signature"],
  "public-key": "signer.pem"
}
```

Give one of `signing-key` and `signer`, not both. Any tool that signs with
Ed25519 fits, such as `gcloud kms asymmetric-sign` or `pkcs11-tool` for a
hardware key. The org node checks each signature against the public key
before using it, so a tool signing with the wrong key is caught at once.

The line every node needs in `org-ca` is the same public key, as
`<public key> organisation`.

## A key kept on one admin's machine

`noosphere cert sign` signs stdin with a key file and prints the signature in
base64, so the org node can reach a key on another machine over SSH:

```json
"signer": {
  "command": ["ssh", "admin-box", "noosphere", "cert", "sign",
              "--signing-key", "/home/carol/noosphere-admin/signing-key"],
  "public-key": "<the public key cert init printed>"
}
```

Restrict that SSH key to this one command on the admin's machine.

## Issuing and revoking with a signer

`noosphere cert issue` and `noosphere cert revoke` take the same choice: give
`--signer-command` as a JSON array and `--public-key` in place of
`--signing-key`:

```sh
noosphere cert revoke \
  --signer-command '["ssh","admin-box","noosphere","cert","sign","--signing-key","/home/carol/noosphere-admin/signing-key"]' \
  --public-key ~/noosphere-admin/signer.pub \
  --subject alice --reason "left" --to /etc/noosphere/revocations.jsonl
```

<strong class="st">Not built.</strong> Enrollment that waits for an admin's
approval, for an organisation whose signing key is on one admin's hardware
key. See [Not built yet and open questions](../../project/roadmap.md).
