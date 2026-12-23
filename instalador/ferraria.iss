; El instalador de Ferraria (CAE-131), con Inno Setup 6. Lo arma .github/workflows/version.yml al publicar una version.
; Para armarlo a mano, desde la carpeta del repo:
;   ISCC.exe /DVersion=0.2.0 /DPrograma=..\target\release\ferraria.exe instalador\ferraria.iss
; Va en la carpeta del usuario: no pide permisos de administrador y Ferraria se puede actualizar sola.
#ifndef Version
  #error Falta /DVersion
#endif
#ifndef Programa
  #define Programa "..\target\release\ferraria.exe"
#endif

#ifndef Conector
  #define Conector "..\target\release\ferraria-agenda.exe"
#endif

[Setup]
; Este numero identifica a Ferraria entre versiones: no se cambia. Esta tambien en src/actualizar.rs
AppId={{6B1F0C52-4F6E-4E0B-9C1D-FE44A41A0131}
AppName=Ferraria
AppVersion={#Version}
AppVerName=Ferraria {#Version}
AppPublisher=Ferraria
AppPublisherURL=https://github.com/RSebgarcia/ferraria
VersionInfoVersion={#Version}
DefaultDirName={localappdata}\Programs\Ferraria
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
DisableProgramGroupPage=yes
DisableDirPage=yes
LicenseFile=..\LICENSE
OutputDir=..\target\instalador
OutputBaseFilename=Ferraria-Setup
SetupIconFile=ferraria.ico
UninstallDisplayIcon={app}\ferraria.exe
UninstallDisplayName=Ferraria
WizardStyle=modern dynamic
Compression=lzma2/max
SolidCompression=yes
CloseApplications=no

[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[CustomMessages]
en.AlIniciar=Start Ferraria when I sign in to Windows
es.AlIniciar=Abrir Ferraria cuando inicio sesión en Windows
en.Abrir=Open Ferraria
es.Abrir=Abrir Ferraria
en.BorrarAjustes=Do you also want to delete your Ferraria settings, notes and to-do list?
es.BorrarAjustes=¿Querés borrar también tus ajustes, notas y pendientes de Ferraria?
en.SigueAbierta=Ferraria is still open and could not be closed. Close it and try again.
es.SigueAbierta=Ferraria sigue abierta y no se pudo cerrar. Cerrala y probá de nuevo.

en.Mudar=Ferraria is already running from another folder.%n%nSwitch to this version, keeping your settings, notes and to-do list? The other folder is not deleted.
es.Mudar=Ferraria ya está abierta desde otra carpeta.%n%n¿Pasar a esta versión, con tus ajustes, notas y pendientes? La otra carpeta no se borra.

[Tasks]
Name: "iniciar"; Description: "{cm:AlIniciar}"

[Files]
Source: "{#Programa}"; DestDir: "{app}"; DestName: "ferraria.exe"; Flags: ignoreversion
; El conector de Claude para la agenda (CAE-149)
Source: "{#Conector}"; DestDir: "{app}"; DestName: "ferraria-agenda.exe"; Flags: ignoreversion
Source: "..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\Ferraria"; Filename: "{app}\ferraria.exe"

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Ferraria"; ValueData: """{app}\ferraria.exe"""; Flags: uninsdeletevalue; Tasks: iniciar

[Run]
Filename: "{app}\ferraria.exe"; Description: "{cm:Abrir}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; Lo que Ferraria deja al lado y no es del usuario
Type: files; Name: "{app}\ferraria.anterior.exe"
Type: files; Name: "{app}\ferraria.mala.exe"
Type: files; Name: "{app}\ferraria.nuevo.exe"
Type: files; Name: "{app}\ferraria-agenda*.exe"
Type: files; Name: "{app}\ferraria*.log"
Type: filesandordirs; Name: "{app}\edge-ferraria"
Type: files; Name: "{userprograms}\Ferraria - Restore the taskbar.lnk"

[Code]
{ La cierra ella misma: asi devuelve la barra de Windows y suelta el programa }
function Cerrar: Boolean;
var
  Codigo: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\ferraria.exe');
  Result := True;
  if FileExists(Exe) then
    Result := Exec(Exe, '--cerrar', '', SW_HIDE, ewWaitUntilTerminated, Codigo) and (Codigo = 0);
end;

{ Borra los conectores viejos que ya nadie usa y devuelve un nombre libre: Claude puede tener abierto mas de uno }
function AUnLado: String;
var
  N: Integer;
  Nombre: String;
begin
  Result := '';
  for N := 1 to 20 do
  begin
    Nombre := ExpandConstant('{app}\ferraria-agenda.viejo');
    if N > 1 then
      Nombre := Nombre + IntToStr(N);
    Nombre := Nombre + '.exe';
    DeleteFile(Nombre);
    if (Result = '') and not FileExists(Nombre) then
      Result := Nombre;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not Cerrar then
    Result := CustomMessage('SigueAbierta')
  else
  begin
    { Si Claude tiene abierto el conector no se puede pisar, pero si correr a un lado }
    RenameFile(ExpandConstant('{app}\ferraria-agenda.exe'), AUnLado);
  end;
end;

procedure CurStepChanged(Paso: TSetupStep);
var
  Codigo: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\ferraria.exe');
  if (Paso = ssPostInstall) and not WizardSilent then
    if Exec(Exe, '--hay-otra', '', SW_HIDE, ewWaitUntilTerminated, Codigo) and (Codigo = 1) then
      if MsgBox(CustomMessage('Mudar'), mbConfirmation, MB_YESNO) = IDYES then
        Exec(Exe, '--mudar', '', SW_HIDE, ewWaitUntilTerminated, Codigo);
end;

procedure CurUninstallStepChanged(Paso: TUninstallStep);
begin
  if Paso = usUninstall then
    Cerrar;
  if (Paso = usPostUninstall) and FileExists(ExpandConstant('{app}\ferraria-estado.toml')) then
    if SuppressibleMsgBox(CustomMessage('BorrarAjustes'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2, IDNO) = IDYES then
    begin
      DelTree(ExpandConstant('{app}\ferraria*.toml'), False, True, False);
      DelTree(ExpandConstant('{app}\ferraria-notas.*'), False, True, False);
      DelTree(ExpandConstant('{app}\ferraria-pendientes.*'), False, True, False);
      DelTree(ExpandConstant('{app}\ferraria-correo.*'), False, True, False);
      DelTree(ExpandConstant('{app}\ferraria-google.*'), False, True, False);
      RemoveDir(ExpandConstant('{app}'));
    end;
end;
