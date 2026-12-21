{{- define "grid0.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "grid0.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name (include "grid0.name" .) | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}

{{- define "grid0.labels" -}}
app.kubernetes.io/name: {{ include "grid0.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version }}
{{- end -}}

{{- define "grid0.selectorLabels" -}}
app.kubernetes.io/name: {{ include "grid0.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "grid0.postgresName" -}}
{{- printf "%s-postgresql" (include "grid0.fullname" .) | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{/* The DATABASE_URL grid0 connects with (always a NOSUPERUSER role). */}}
{{- define "grid0.databaseUrl" -}}
{{- if .Values.postgresql.enabled -}}
{{- $pw := required "postgresql.appPassword is required when postgresql.enabled" .Values.postgresql.appPassword -}}
{{- printf "postgres://%s:%s@%s:5432/%s" .Values.postgresql.appUser $pw (include "grid0.postgresName" .) .Values.postgresql.database -}}
{{- else -}}
{{- required "externalDatabase.url is required when postgresql.enabled is false" .Values.externalDatabase.url -}}
{{- end -}}
{{- end -}}
