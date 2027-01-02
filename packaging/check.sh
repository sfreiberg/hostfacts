#!/bin/sh
# Runs a built hostfacts and checks it's the one that was asked for: that it
# says the version being released and the commit it was built from, and that
# it can gather facts on the system it was built for.
#
#   packaging/check.sh target/x86_64-unknown-linux-musl/release 0.1.0 3f2a9c1e…
set -eu
folder=$1
version=$2
commit=$3

hostfacts=$folder/hostfacts
said=$("$hostfacts" version --query .version --raw-output)
if [ "$said" != "$version" ]; then
  echo "It says it's version $said, and $version is being released" >&2
  exit 1
fi

# A build says the first seven characters of its commit, and says so if what
# it was built from had been changed since.
built_from=$("$hostfacts" version --query .commit --raw-output)
case $commit in
  "$built_from"*) ;;
  *)
    echo "It says it was built from $built_from, and this is $commit" >&2
    exit 1
    ;;
esac

kernel=$("$hostfacts" --query .kernel --raw-output)
echo "hostfacts $said, built from $built_from, gathers facts on $kernel"
