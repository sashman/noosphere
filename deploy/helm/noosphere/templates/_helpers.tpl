{{- define "noosphere.name" -}}
{{- .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "noosphere.fullname" -}}
{{- if contains .Chart.Name .Release.Name -}}
{{- .Release.Name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name .Chart.Name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "noosphere.selectorLabels" -}}
app.kubernetes.io/name: {{ include "noosphere.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "noosphere.labels" -}}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{ include "noosphere.selectorLabels" . }}
app.kubernetes.io/version: {{ .Values.image.tag | default .Chart.AppVersion | quote }}
app.kubernetes.io/component: org-node
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end -}}

{{- define "noosphere.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{- .Values.serviceAccount.name | default (include "noosphere.fullname" .) -}}
{{- else -}}
{{- .Values.serviceAccount.name | default "default" -}}
{{- end -}}
{{- end -}}

{{- define "noosphere.image" -}}
{{ .Values.image.repository }}:{{ .Values.image.tag | default .Chart.AppVersion }}
{{- end -}}

{{/* The enrollment settings, with the paths the chart owns filled in. */}}
{{- define "noosphere.enrollSettings" -}}
{{- $s := deepCopy .Values.enroll.settings -}}
{{- if .Values.enroll.signingKey.existingSecret -}}
{{- $_ := set $s "signing-key" (printf "/etc/noosphere/signing/%s" .Values.enroll.signingKey.secretKey) -}}
{{- end -}}
{{- $_ := set $s "audit" (ternary "audit.jsonl" "off" .Values.enroll.audit) -}}
{{- if not (hasKey $s "audit-split") -}}
{{- $_ := set $s "audit-split" "monthly" -}}
{{- end -}}
{{- if .Values.enroll.scim.enabled -}}
{{- $_ := set $s "scim" (dict "listen" (printf "0.0.0.0:%v" .Values.enroll.scim.port) "token-file" (printf "/etc/noosphere/scim/%s" .Values.enroll.scim.tokenSecretKey)) -}}
{{- end -}}
{{- toPrettyJson $s -}}
{{- end -}}

{{/* The console's settings, listening in the pod and auditing in its own
     folder on the volume (console/audit.jsonl). */}}
{{- define "noosphere.consoleSettings" -}}
{{- $s := deepCopy .Values.console.settings -}}
{{- $_ := set $s "listen" (printf "0.0.0.0:%v" .Values.console.port) -}}
{{- $_ := set $s "audit" (ternary "/var/lib/noosphere-console/audit.jsonl" "off" .Values.enroll.audit) -}}
{{- if not (hasKey $s "audit-split") -}}
{{- $_ := set $s "audit-split" "monthly" -}}
{{- end -}}
{{- if .Values.console.clientSecret.existingSecret -}}
{{- $oidc := get $s "oidc" | default dict -}}
{{- $_ := set $oidc "client-secret-file" (printf "/etc/noosphere/console-secret/%s" .Values.console.clientSecret.secretKey) -}}
{{- $_ := set $s "oidc" $oidc -}}
{{- end -}}
{{- toPrettyJson $s -}}
{{- end -}}

{{/* The state volume's claim: the one given, or the chart's own. */}}
{{- define "noosphere.claimName" -}}
{{- .Values.persistence.existingClaim | default (printf "%s-data" (include "noosphere.fullname" .)) -}}
{{- end }}
