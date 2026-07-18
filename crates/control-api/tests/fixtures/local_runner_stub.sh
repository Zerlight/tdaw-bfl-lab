#!/bin/bash
set -eu

run_id=
artifact_path=
config_path=

while [ "$#" -gt 0 ]; do
  case "$1" in
    --event-schema)
      shift 2
      ;;
    --run-id)
      run_id=$2
      shift 2
      ;;
    --artifact-path)
      artifact_path=$2
      shift 2
      ;;
    --config)
      config_path=$2
      shift 2
      ;;
    *)
      exit 64
      ;;
  esac
done

test -n "$run_id"
test -n "$artifact_path"
test -f "$config_path"

if [ "${DATABASE_URL+x}" = x ] || [ "${TDAW_DATABASE_URL+x}" = x ]; then
  database_credentials_present=true
else
  database_credentials_present=false
fi
if [ "${DOCKER_HOST+x}" = x ] || [ "${DOCKER_CONFIG+x}" = x ]; then
  docker_control_present=true
else
  docker_control_present=false
fi

printf '{"artifact_path":"%s","config_path":"%s","database_credentials_present":%s,"docker_control_present":%s,"run_id":"%s"}\n' \
  "$artifact_path" "$config_path" "$database_credentials_present" "$docker_control_present" "$run_id" \
  > "$artifact_path/boundary-observation.json"

while [ ! -f "$artifact_path/.control-stop-request" ]; do
  sleep 0.05
done
